import Charts
import Network
import NetworkExtension
import SwiftUI

private func endpointIP(_ host: String) -> String {
  if IPv4Address(host) != nil || IPv6Address(host) != nil { return host }
  var result: UnsafeMutablePointer<addrinfo>?
  guard getaddrinfo(host, nil, nil, &result) == 0, let first = result else {
    return "IP недоступен"
  }
  defer { freeaddrinfo(first) }
  var buf = [CChar](repeating: 0, count: Int(NI_MAXHOST))
  guard
    getnameinfo(
      first.pointee.ai_addr, first.pointee.ai_addrlen, &buf, socklen_t(buf.count), nil, 0,
      NI_NUMERICHOST) == 0
  else { return "IP недоступен" }
  return "DNS " + String(cString: buf)
}

struct Endpoint: Identifiable, Codable {
  let id: UUID
  let link: String
  var title: String {
    guard let fragment = link.split(separator: "#", maxSplits: 1).dropFirst().first else {
      return "Сервер"
    }
    let title = String(fragment).removingPercentEncoding ?? String(fragment)
    if let host = URLComponents(string: link)?.host?.trimmingCharacters(
      in: CharacterSet(charactersIn: "[]")),
      IPv4Address(host) != nil || IPv6Address(host) != nil
    {
      return title.replacingOccurrences(of: host, with: "Сервер")
    }
    return title
  }
}
struct Entry: Identifiable {
  let id = UUID(), date = Date()
  let message: String
  let error: Bool
}
struct Meter: Identifiable {
  let id = Date()
  let down: Double
  let up: Double
}

@MainActor final class Client: ObservableObject {
  @Published var servers = [Endpoint]()
  @Published var selected: UUID?
  @Published var state: NEVPNStatus = .disconnected
  @Published var events = [Entry]()
  @Published var rates = [Meter]()
  @Published var total: [Int64] = [0, 0]
  @Published var busy = false
  @Published private(set) var revealedIP: String?
  private var revealID = UUID()
  func hideIP() {
    revealID = UUID()
    revealedIP = nil
  }
  func toggleIP() {
    guard revealedIP == nil, state == .connected,
      let session = manager?.connection as? NETunnelProviderSession
    else {
      hideIP()
      return
    }
    let id = UUID()
    revealID = id
    revealedIP = "…"
    Task { [weak self] in
      try? await Task.sleep(nanoseconds: 10_000_000_000)
      if self?.revealID == id { self?.hideIP() }
    }
    do {
      try session.sendProviderMessage(Data([2])) { [weak self] data in
        let host = data.flatMap { String(data: $0, encoding: .utf8) }
        Task { @MainActor in
          guard let self, self.revealID == id else { return }
          let address = await Task.detached { host.map(endpointIP) ?? "IP недоступен" }.value
          guard self.revealID == id, self.state == .connected else { return }
          self.revealedIP = address
        }
      }
    } catch { revealedIP = "IP недоступен" }
  }
  private var last: Date?
  private var manager: NETunnelProviderManager?
  private let file = URL.applicationSupportDirectory.appending(path: "servers.json")
  private let provider = Bundle.main.bundleIdentifier! + ".tunnel"
  var running: Bool { state == .connected || state == .connecting || state == .reasserting }
  func log(_ text: String, _ error: Bool = false) {
    events.insert(Entry(message: text, error: error), at: 0)
    if events.count > 500 { events.removeLast() }
  }
  func load() async {
    if let data = try? Data(contentsOf: file),
      let list = try? JSONDecoder().decode([Endpoint].self, from: data)
    {
      servers = list
      selected = list.first?.id
    }
    do {
      manager = try await NETunnelProviderManager.loadAllFromPreferences().first {
        ($0.protocolConfiguration as? NETunnelProviderProtocol)?.providerBundleIdentifier
          == self.provider
      }
      refresh()
    } catch { log("Не удалось прочитать профиль VPN", true) }
  }
  func refresh() {
    let next = manager?.connection.status ?? .disconnected
    guard state != next else { return }
    hideIP()
    state = next
    if next == .connected {
      last = nil
      total = [0, 0]
      rates = []
      log("VPN подключён")
    }
    if next == .disconnected { log("VPN отключён") }
  }
  func sample() {
    guard state == .connected, let session = manager?.connection as? NETunnelProviderSession else {
      return
    }
    try? session.sendProviderMessage(Data([1])) { [weak self] data in
      guard let data, let pair = try? JSONDecoder().decode([Int64].self, from: data),
        pair.count == 2
      else { return }
      Task { @MainActor in
        guard let self, self.state == .connected else { return }
        let now = Date()
        if let last = self.last {
          let span = max(now.timeIntervalSince(last), 0.01)
          self.rates.append(
            Meter(
              down: Double(max(0, pair[0] - self.total[0])) / span,
              up: Double(max(0, pair[1] - self.total[1])) / span))
          if self.rates.count > 60 { self.rates.removeFirst() }
        }
        self.total = pair
        self.last = now
      }
    }
  }
  func add(_ input: String) async {
    busy = true
    defer { busy = false }
    do {
      var text = input.trimmingCharacters(in: .whitespacesAndNewlines)
      if let url = URL(string: text), url.scheme == "https" {
        var request = URLRequest(url: url, timeoutInterval: 18)
        request.setValue("Anemone/0.1", forHTTPHeaderField: "User-Agent")
        if url.host == "sub.okoshkovpn.com" {
          let defaults = UserDefaults.standard
          let id =
            defaults.string(forKey: "install")
            ?? UUID().uuidString.replacingOccurrences(of: "-", with: "")
          defaults.set(id, forKey: "install")
          request.setValue(id, forHTTPHeaderField: "X-Hwid")
          request.setValue("iOS", forHTTPHeaderField: "X-Device-OS")
          request.setValue("iPhone", forHTTPHeaderField: "X-Device-Model")
        }
        let session = URLSession(
          configuration: .ephemeral, delegate: NoRedirect(), delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let (data, response) = try await session.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200, data.count <= 2_000_000 else {
          throw URLError(.badServerResponse)
        }
        text = String(decoding: data, as: UTF8.self)
        if !text.contains("://"),
          let decoded = Data(base64Encoded: text, options: .ignoreUnknownCharacters)
        {
          text = String(decoding: decoded, as: UTF8.self)
        }
      }
      var seen = Set(servers.map(\.link))
      let incoming = text.components(separatedBy: .newlines).compactMap { line -> Endpoint? in
        guard line.hasPrefix("vless://") || line.hasPrefix("trojan://"),
          let url = URLComponents(string: line), url.host != nil, url.user != nil,
          let port = url.port, port > 1, port <= 65535, seen.insert(line).inserted
        else { return nil }
        return Endpoint(id: UUID(), link: line)
      }
      guard !incoming.isEmpty else { throw URLError(.cannotParseResponse) }
      let result = servers + incoming.prefix(500)
      try FileManager.default.createDirectory(
        at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
      try JSONEncoder().encode(result).write(to: file, options: [.atomic, .completeFileProtection])
      servers = result
      if selected == nil { selected = servers.first?.id }
      log("Добавлено серверов - \(min(incoming.count,500))")
    } catch { log("Не удалось добавить серверы. Проверьте ссылку и дубликаты.", true) }
  }
  func toggle(mtu: Int) async {
    if running {
      hideIP()
      manager?.connection.stopVPNTunnel()
      return
    }
    guard let server = servers.first(where: { $0.id == selected }) else { return }
    busy = true
    defer { busy = false }
    do {
      let vpn = manager ?? NETunnelProviderManager()
      let proto = NETunnelProviderProtocol()
      proto.providerBundleIdentifier = provider
      proto.serverAddress = "Anemone"
      vpn.protocolConfiguration = proto
      vpn.localizedDescription = "Anemone"
      vpn.isEnabled = true
      try await vpn.saveToPreferences()
      try await vpn.loadFromPreferences()
      manager = vpn
      guard let connection = vpn.connection as? NETunnelProviderSession else {
        throw URLError(.cannotConnectToHost)
      }
      try connection.startTunnel(options: [
        "link": server.link as NSString, "mtu": NSNumber(value: mtu),
      ])
      log("Запуск VPN")
      refresh()
    } catch { log("Не удалось запустить VPN", true) }
  }
}
private final class NoRedirect: NSObject, URLSessionTaskDelegate {
  func urlSession(
    _ session: URLSession, task: URLSessionTask,
    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
    completionHandler: @escaping (URLRequest?) -> Void
  ) { completionHandler(nil) }
}
@main struct Anemone: App {
  @Environment(\.scenePhase) private var scenePhase
  @StateObject private var client = Client()
  @State private var input = ""
  @State private var search = ""
  @State private var adding = false
  @AppStorage("mtu") private var mtu = 1500
  private let accent = Color(red: 0.93, green: 0.55, blue: 0.98)
  var body: some Scene {
    WindowGroup {
      TabView {
        NavigationStack {
          VStack(spacing: 0) {
            HStack {
              Image("Earth").resizable().scaledToFit()
              VStack {
                if client.state == .connected {
                  Button {
                    client.toggleIP()
                  } label: {
                    Label(
                      client.revealedIP ?? "Reveal IP",
                      systemImage: client.revealedIP == nil ? "eye" : "eye.slash"
                    )
                    .font(.subheadline.weight(.semibold)).lineLimit(2).minimumScaleFactor(0.65)
                    .privacySensitive()
                  }.onDisappear { client.hideIP() }
                } else {
                  Text(client.running ? "Подключение…" : "Anemone").font(.headline)
                }
                Button(client.running ? "Отключиться" : "Подключиться") {
                  Task { await client.toggle(mtu: mtu) }
                }
                .buttonStyle(.borderedProminent).buttonBorderShape(.capsule).foregroundStyle(.black)
                .disabled(client.busy || client.selected == nil)
              }
            }.frame(maxHeight: 210).padding(.horizontal)
            List(client.servers) { item in
              Button {
                client.selected = item.id
              } label: {
                HStack {
                  VStack(alignment: .leading) {
                    Text(item.title).foregroundStyle(.white)
                    Text(item.link.hasPrefix("vless") ? "VLESS" : "Trojan").font(.caption)
                      .foregroundStyle(.secondary)
                  }
                  Spacer()
                  if client.selected == item.id { Image(systemName: "checkmark.circle.fill") }
                }
              }.disabled(client.running)
            }.overlay {
              if client.servers.isEmpty { Button("Добавить подписку") { adding = true } }
            }
          }.navigationTitle("Anemone").navigationBarTitleDisplayMode(.inline)
            .toolbar {
              Button {
                adding = true
              } label: {
                Image(systemName: "plus")
              }
            }
        }.tabItem { Label("Серверы", systemImage: "server.rack") }
        NavigationStack {
          List {
            Chart(client.rates) { point in
              LineMark(
                x: .value("Время", point.id), y: .value("Байт в секунду", point.down),
                series: .value("Тип", "Приём")
              ).foregroundStyle(.pink)
              LineMark(
                x: .value("Время", point.id), y: .value("Байт в секунду", point.up),
                series: .value("Тип", "Отдача")
              ).foregroundStyle(.purple)
            }.frame(height: 190)
            ForEach(0..<2) { index in
              LabeledContent(
                index == 0 ? "Принято" : "Отправлено",
                value: ByteCountFormatter.string(
                  fromByteCount: client.total[index], countStyle: .binary))
            }
          }.navigationTitle("Статистика")
        }.tabItem { Label("Статистика", systemImage: "chart.bar") }
        NavigationStack {
          List(
            client.events.filter {
              search.isEmpty || $0.message.localizedCaseInsensitiveContains(search)
            }
          ) { event in
            VStack(alignment: .leading) {
              Text(event.date.formatted()).font(.caption).foregroundStyle(.secondary)
              Text(event.message).foregroundStyle(event.error ? .red : accent)
            }
          }.searchable(text: $search).navigationTitle("Логи")
        }.tabItem { Label("Логи", systemImage: "list.bullet") }
        NavigationStack {
          Form { Stepper("MTU  \(mtu)", value: $mtu, in: 1280...1500) }.navigationTitle("Настройки")
        }.tabItem { Label("Настройки", systemImage: "gearshape") }
      }.preferredColorScheme(.dark).tint(accent)
        .task { await client.load() }
        .onChange(of: scenePhase) { phase in if phase != .active { client.hideIP() } }
        .onReceive(NotificationCenter.default.publisher(for: .NEVPNStatusDidChange)) { _ in
          client.refresh()
        }
        .onReceive(Timer.publish(every: 1, on: .main, in: .common).autoconnect()) { _ in
          client.sample()
        }
        .alert("Новая подписка", isPresented: $adding) {
          SecureField("HTTPS, VLESS или Trojan", text: $input)
          Button("Добавить") {
            let value = input
            input = ""
            Task { await client.add(value) }
          }
          Button("Отмена", role: .cancel) { input = "" }
        }
    }
  }
}
