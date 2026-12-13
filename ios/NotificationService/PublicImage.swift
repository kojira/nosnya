import Foundation
import Network
import Security
import ImageIO
import UIKit

/// Resolve once, connect to that exact public address and authenticate TLS with
/// the original hostname. No cookies, credentials, redirects or local proxies.
enum PublicImage {
    private static let limit = 2 * 1024 * 1024

    static func address(_ ip: String) -> NWEndpoint.Host? {
        if let v4 = IPv4Address(ip) {
            let b = [UInt8](v4.rawValue)
            switch (b[0], b[1], b[2]) {
            case (0, _, _), (10, _, _), (100, 64...127, _), (127, _, _), (169, 254, _),
                 (172, 16...31, _), (192, 168, _), (192, 0, _), (192, 88, 99), (198, 18...19, _),
                 (198, 51, 100), (203, 0, 113), (224..., _, _): return nil
            default: return .ipv4(v4)
            }
        }
        guard let v6 = IPv6Address(ip) else { return nil }
        let b = [UInt8](v6.rawValue)
        guard (32...63).contains(b[0]), !(b[0] == 63 && b[1] >= 240),
              !(b[0] == 32 && (b[1] == 2 || (b[1] == 1 && (b[2] < 2 || (b[2] == 13 && b[3] == 184))))) else { return nil }
        return .ipv6(v6)
    }

    private static func resolve(_ host: String) -> NWEndpoint.Host? {
        var first: UnsafeMutablePointer<addrinfo>?
        guard getaddrinfo(host, nil, nil, &first) == 0 else { return nil }
        defer { freeaddrinfo(first) }
        var next = first
        while let node = next {
            next = node.pointee.ai_next
            var name = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            if getnameinfo(node.pointee.ai_addr, node.pointee.ai_addrlen, &name, socklen_t(name.count), nil, 0, NI_NUMERICHOST) == 0,
               let dest = address(String(cString: name)) { return dest }
        }
        return nil
    }

    static func load(_ value: String?, side: Int) async -> Data? {
        guard let value, value.utf8.count <= 1024,
              let url = URLComponents(string: value), url.scheme == "https", url.port == nil,
              url.user == nil, url.password == nil, let host = url.host?.lowercased(),
              host.contains("."), !host.hasSuffix(".local"), !host.hasSuffix("."),
              host.utf8.allSatisfy({ (97...122).contains($0) || (48...57).contains($0) || $0 == 45 || $0 == 46 }),
              let dest = resolve(host), !Task.isCancelled else { return nil }
        let tls = NWProtocolTLS.Options()
        sec_protocol_options_set_tls_server_name(tls.securityProtocolOptions, host)
        sec_protocol_options_set_min_tls_protocol_version(tls.securityProtocolOptions, .TLSv12)
        let connection = NWConnection(host: dest, port: .https, using: NWParameters(tls: tls))
        let path = (url.percentEncodedPath.isEmpty ? "/" : url.percentEncodedPath) + (url.percentEncodedQuery.map { "?" + $0 } ?? "")
        let request = "GET \(path) HTTP/1.1\r\nHost: \(host)\r\nConnection: close\r\nAccept: image/*\r\n\r\n"
        let transfer = Transfer(connection)
        guard let raw = await transfer.fetch(request), !Task.isCancelled, let body = response(raw) else { return nil }
        return thumbnail(body, side: side)
    }

    // All callbacks are serialized on one queue, including the timeout.
    private final class Transfer: @unchecked Sendable {
        let connection: NWConnection
        let queue = DispatchQueue(label: "notification.image")
        var done: CheckedContinuation<Data?, Never>?
        var data = Data()
        init(_ connection: NWConnection) { self.connection = connection }
        func fetch(_ request: String) async -> Data? {
            await withCheckedContinuation { continuation in
                done = continuation
                queue.asyncAfter(deadline: .now() + 3) { self.finish(nil) }
                connection.start(queue: queue)
                connection.send(content: Data(request.utf8), completion: .contentProcessed { error in
                    if error != nil { self.finish(nil) } else { self.receive() }
                })
            }
        }
        func finish(_ result: Data?) {
            guard let continuation = done else { return }
            done = nil
            connection.cancel()
            continuation.resume(returning: result)
        }
        func receive() {
            guard done != nil else { return }
            connection.receive(minimumIncompleteLength: 1, maximumLength: 32768) { bytes, _, end, error in
                guard error == nil else { self.finish(nil); return }
                if let bytes { self.data.append(bytes) }
                if self.data.count > limit { self.finish(nil) }
                else if end { self.finish(self.data) }
                else { self.receive() }
            }
        }
    }

    static func response(_ raw: Data) -> Data? {
        guard let boundary = raw.range(of: Data("\r\n\r\n".utf8)), boundary.upperBound <= 16384,
              let header = String(data: raw[..<boundary.lowerBound], encoding: .ascii)?.lowercased() else { return nil }
        let lines = header.components(separatedBy: "\r\n")
        guard lines.first?.split(separator: " ").dropFirst().first == "200",
              lines.contains(where: { $0.hasPrefix("content-type: image/") }) else { return nil }
        var payload = raw[boundary.upperBound...]
        if !header.contains("transfer-encoding: chunked") { return Data(payload) }
        let crlf = Data("\r\n".utf8)
        var decoded = Data()
        while let delimiter = payload.prefix(64).range(of: crlf) {
            guard let size = Int(String(decoding: payload[..<delimiter.lowerBound], as: UTF8.self), radix: 16), size >= 0 else { return nil }
            if size == 0 { return decoded }
            payload = payload[delimiter.upperBound...]
            guard size <= payload.count - 2 else { return nil }
            decoded.append(payload.prefix(size))
            payload = payload.dropFirst(size + 2)
        }
        return nil
    }

    static func thumbnail(_ data: Data, side: Int) -> Data? {
        guard let src = CGImageSourceCreateWithData(data as CFData, [kCGImageSourceShouldCache: false] as CFDictionary),
              let type = CGImageSourceGetType(src) as String?,
              ["public.jpeg", "public.png", "public.heic", "com.compuserve.gif", "org.webmproject.webp"].contains(type),
              let props = CGImageSourceCopyPropertiesAtIndex(src, 0, nil) as? [CFString: Any],
              let w = props[kCGImagePropertyPixelWidth] as? Int, let h = props[kCGImagePropertyPixelHeight] as? Int,
              w > 0, h > 0, w <= 12_000_000 / h,
              let image = CGImageSourceCreateThumbnailAtIndex(src, 0, [kCGImageSourceThumbnailMaxPixelSize: side,
                  kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true] as CFDictionary) else { return nil }
        return UIImage(cgImage: image).jpegData(compressionQuality: 0.82)
    }
}
