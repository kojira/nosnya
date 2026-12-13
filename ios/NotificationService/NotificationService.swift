import UserNotifications
import Intents

/// Preserve navigation/session data, badge and sound even if the system cannot
/// build a communication notification, an image fails, or time expires.
final class NotificationService: UNNotificationServiceExtension, @unchecked Sendable {
    private let lock = NSLock()
    private var completion: ((UNNotificationContent) -> Void)?
    private var original: UNNotificationContent?

    override func didReceive(_ request: UNNotificationRequest, withContentHandler handler: @escaping (UNNotificationContent) -> Void) {
        let content = request.content
        guard let info = content.userInfo["media"] as? [String: Any], let author = info["author"] as? String,
              author.count == 64, author.allSatisfy(\.isHexDigit) else { handler(content); return }
        lock.withLock { completion = handler; original = content }
        DispatchQueue.global().asyncAfter(deadline: .now() + 5) { [weak self] in self?.finish(nil) }
        let image = info["image"] as? String
        let avatar = info["avatar"] as? String
        let name = info["name"] as? String ?? String(author.prefix(12))
        Task {
            async let photo = PublicImage.load(image, side: 1000)
            async let icon = PublicImage.load(avatar, side: 144)
            let (picture, profile) = await (photo, icon)
            guard lock.withLock({ completion != nil }) else { return }
            var result = content
            if let profile {
                let sender = INPerson(personHandle: INPersonHandle(value: author, type: .unknown), nameComponents: nil,
                                      displayName: name, image: INImage(imageData: profile), contactIdentifier: nil,
                                      customIdentifier: author)
                let intent = INSendMessageIntent(recipients: nil, outgoingMessageType: .outgoingMessageText,
                                                 content: content.body, speakableGroupName: nil,
                                                 conversationIdentifier: author, serviceName: nil, sender: sender, attachments: nil)
                intent.setImage(sender.image, forParameterNamed: \.sender)
                let interaction = INInteraction(intent: intent, response: nil)
                interaction.direction = .incoming
                try? await interaction.donate()
                result = (try? content.updating(from: intent)) ?? content
            }
            if let picture, let mutable = result.mutableCopy() as? UNMutableNotificationContent {
                let file = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".jpg")
                if (try? picture.write(to: file, options: .atomic)) != nil,
                   let attachment = try? UNNotificationAttachment(identifier: "post", url: file) {
                    mutable.attachments = [attachment]
                    result = mutable
                }
            }
            finish(result)
        }
    }

    override func serviceExtensionTimeWillExpire() { finish(nil) }

    private func finish(_ updated: UNNotificationContent?) {
        let callback = lock.withLock { () -> (() -> Void)? in
            guard let completion, let content = updated ?? original else { return nil }
            self.completion = nil
            self.original = nil
            return { completion(content) }
        }
        callback?()
    }
}
