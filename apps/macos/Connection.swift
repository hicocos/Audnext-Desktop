import AppKit
import Network
import Darwin

// Send only addresses belonging to active LAN interfaces to the transport.
// A new path invalidates an earlier decision even when DHCP reuses an IP.
final class LANMonitor {
    private let monitor = NWPathMonitor()
    init() {
        monitor.pathUpdateHandler = { path in
            aud_network_changed("")
            guard path.status == .satisfied else {
                aud_network_cost(path.status == .unsatisfied ? 3 : 0)
                return
            }
            aud_network_cost(path.isExpensive || path.isConstrained ? 2 : 1)
            let allowed = Set(path.availableInterfaces.filter {
                ($0.type == .wifi || $0.type == .wiredEthernet) && path.usesInterfaceType($0.type)
            }.map(\.name))
            var head: UnsafeMutablePointer<ifaddrs>?
            guard getifaddrs(&head) == 0, let head else { return }
            defer { freeifaddrs(head) }
            var list = [String]()
            for node in sequence(first: head, next: { $0.pointee.ifa_next }) {
                let item = node.pointee
                guard allowed.contains(String(cString: item.ifa_name)), let addr = item.ifa_addr,
                      [AF_INET, AF_INET6].contains(Int32(addr.pointee.sa_family)) else { continue }
                var host = [CChar](repeating: 0, count: Int(NI_MAXHOST))
                if getnameinfo(addr, socklen_t(addr.pointee.sa_len), &host, socklen_t(host.count), nil, 0, NI_NUMERICHOST) == 0 {
                    list.append(String(cString: host))
                }
            }
            aud_network_changed(list.joined(separator: " "))
        }
        monitor.start(queue: DispatchQueue(label: "com.audnext.network"))
    }
    deinit { monitor.cancel() }
}

struct PanelCommand: Decodable, Sendable {
    let label, action, key, confirm: String
    var prompt, value: String
    let icon, tone, hint, keywords: String?
    let enter: Bool?
    let badge: UInt32?
    let arg: Int64
}

struct TransferSummary: Decodable, Sendable {
    let ready, pending, paused, failed: Int
    let size, duration, free, query, location: String
    let count, due, refresh: Int
    let offline: Bool
}

struct TransferLine: Decodable, Sendable {
    let label, caption: String
    let warning: Bool
    let listened: Int
}

struct RowMeter: Decodable, Sendable {
    let state, fraction: Int
}

struct ReadingSummary: Decodable, Sendable {
    let kind, headline, caption, query, placeholder, location, empty, guidance: String
    var notes: Bool { ["notebook", "marks", "select", "books", "compare"].contains(kind) }
}

struct ReadingPaper: Decodable, Sendable {
    let badge, number, cover: String
    let warning: Bool
    let progress: Int
}

struct PanelEntry: Decodable, Sendable {
    let paper: ReadingPaper?
    var cover: Data? = nil
    let transfer: TransferLine?
    let meter: RowMeter?
    let emblem: String?
    let actions: [PanelCommand]
    let key, title, info, detail: String
    let at: Int64
    let flags: Int
}
struct PanelData: Decodable, Sendable {
    var picture: Data? = nil
    let actions: [PanelCommand]
    var previous: String?
    var offset: Int64?
    let transfers: TransferSummary?
    let reading: ReadingSummary?
    let navigate: String
    let title, note, next: String
    let value: Int64
    let flags: Int
    var rows: [PanelEntry]
}

@MainActor
func confirmChoice(_ title: String, _ text: String, _ accept: String, destructive: Bool = false) -> Bool {
    let alert = NSAlert()
    alert.messageText = title
    alert.informativeText = text
    alert.addButton(withTitle: "取消")
    alert.addButton(withTitle: accept).hasDestructiveAction = destructive
    return alert.runModal() == .alertSecondButtonReturn
}

@MainActor
func confirmLAN(_ origin: String) -> UInt64 {
    let n = aud_network_generation()
    guard n > 0 else {
        let alert = NSAlert()
        alert.messageText = "请先连接可信的 Wi-Fi 或有线网络"
        alert.informativeText = "仅支持局域网私有 IP 和端口。网络变化后需重新确认。"
        alert.runModal()
        return 0
    }
    return confirmChoice("此局域网站点未加密", "\(origin)\n密码和会话凭据将以明文传输，局域网中的其他人可能看到它们。仅在可信网络中继续。建议优先使用 HTTPS。切换网络或退出应用后需重新确认。", "确认并连接") ? n : 0
}
