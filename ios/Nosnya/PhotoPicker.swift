import PhotosUI
import UIKit
import UniformTypeIdentifiers

/// One-photo picker presented straight from UIKit, on the topmost view
/// controller. No SwiftUI state shows or hides it, so redrawing the screen
/// underneath (model ticks) cannot reset or close it.
@MainActor
enum PhotoPicker {
    /// the picker's delegate is weak: keep the open session alive here
    private static var session: PhotoPickerSession?

    /// `done` runs on the main actor with the image data and its type, or nil
    /// when the photo could not be read. Cancelling calls nothing.
    static func pickImage(_ done: @escaping (Data?, UTType?) -> Void) {
        guard session == nil, let top = topViewController() else { return }
        var config = PHPickerConfiguration(photoLibrary: .shared())
        config.filter = .images
        config.selectionLimit = 1
        let picker = PHPickerViewController(configuration: config)
        let s = PhotoPickerSession(done: done)
        session = s
        picker.delegate = s
        top.present(picker, animated: true)
    }

    fileprivate static func finished() { session = nil }

    private static func topViewController() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        let scene = scenes.first { $0.activationState == .foregroundActive } ?? scenes.first
        var top = scene?.windows.first { $0.isKeyWindow }?.rootViewController
        while let next = top?.presentedViewController, !next.isBeingDismissed { top = next }
        return top
    }
}

private final class PhotoPickerSession: NSObject, PHPickerViewControllerDelegate {
    let done: (Data?, UTType?) -> Void

    init(done: @escaping (Data?, UTType?) -> Void) { self.done = done }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: true)
        let done = done
        Task { @MainActor in PhotoPicker.finished() }
        guard let provider = results.first?.itemProvider else { return }
        // keep the original format (GIF stays animated, HEIC keeps its colour profile)
        let type = provider.registeredTypeIdentifiers.compactMap(UTType.init).first { $0.conforms(to: .image) } ?? .image
        _ = provider.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in
            Task { @MainActor in done(data, data == nil ? nil : type) }
        }
    }
}
