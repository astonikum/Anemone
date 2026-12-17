import Foundation
import LibXray
import NetworkExtension

private enum TunnelError: Error { case invalidSource, engine, descriptor, packet }
private let io = DispatchQueue(label: "app.anemone.packets")

private func invoke(_ method: String, _ payload: [String: Any] = [:]) throws -> [String: Any] {
  let json = try JSONSerialization.data(withJSONObject: [
    "apiVersion": 3, "method": method, "payload": payload,
  ])
  var bytes = String(decoding: json, as: UTF8.self).utf8CString
  guard let result = bytes.withUnsafeMutableBufferPointer({ CGoInvoke($0.baseAddress) }) else {
    throw TunnelError.engine
  }
  defer { CGoFree(result) }
  guard
    let response = try JSONSerialization.jsonObject(
      with: Data(bytes: result, count: strlen(result))) as? [String: Any],
    response["success"] as? Bool == true
  else { throw TunnelError.engine }
  return response["data"] as? [String: Any] ?? [:]
}

// Adapt Apple's public packetFlow API to Xray's Darwin TUN framing.
final class PacketTunnel: NEPacketTunnelProvider {
  private var down: Int64 = 0, up: Int64 = 0
  private var socket: Int32 = -1
  private var reader: DispatchSourceRead?
  private var generation = 0
  private var endpoint: String?

  override func startTunnel(
    options: [String: NSObject]?, completionHandler: @escaping (Error?) -> Void
  ) {
    guard let link = options?["link"] as? String,
      link.hasPrefix("vless://") || link.hasPrefix("trojan://"),
      !link.contains(where: { $0.isNewline })
    else {
      completionHandler(TunnelError.invalidSource)
      return
    }
    let mtu = min(1500, max(1280, (options?["mtu"] as? NSNumber)?.intValue ?? 1500))
    let settings = NEPacketTunnelNetworkSettings(tunnelRemoteAddress: "127.0.0.1")
    settings.mtu = NSNumber(value: mtu)
    let v4 = NEIPv4Settings(addresses: ["10.77.0.2"], subnetMasks: ["255.255.255.255"])
    v4.includedRoutes = [NEIPv4Route.default()]
    let v6 = NEIPv6Settings(addresses: ["fd77::2"], networkPrefixLengths: [128])
    v6.includedRoutes = [NEIPv6Route.default()]
    settings.ipv4Settings = v4
    settings.ipv6Settings = v6
    let dns = NEDNSSettings(servers: ["1.1.1.1", "1.0.0.1"])
    dns.matchDomains = [""]
    settings.dnsSettings = dns
    setTunnelNetworkSettings(settings) { error in
      if let error {
        completionHandler(error)
        return
      }
      io.async {
        do {
          try self.startEngine(link, mtu)
          completionHandler(nil)
        } catch {
          self.shutdown()
          completionHandler(error)
        }
      }
    }
  }

  private func startEngine(_ link: String, _ mtu: Int) throws {
    down = 0
    up = 0
    let config = try invoke("convertShareLinksToXrayJson", ["text": link])
    guard let outbounds = config["outbounds"] as? [[String: Any]], outbounds.count == 1 else {
      throw TunnelError.invalidSource
    }
    var pair = [Int32](repeating: -1, count: 2)
    guard socketpair(AF_UNIX, SOCK_DGRAM, 0, &pair) == 0 else { throw TunnelError.descriptor }
    defer { close(pair[1]) }
    socket = pair[0]
    guard fcntl(socket, F_SETFL, O_NONBLOCK) == 0 else { throw TunnelError.descriptor }
    let data = try JSONSerialization.data(withJSONObject: [
      "env": ["xray.tun.fd": String(pair[1])],
      "log": ["loglevel": "none"],
      "inbounds": [["protocol": "tun", "settings": ["mtu": mtu]]],
      "outbounds": outbounds,
    ])
    _ = try invoke("runXray", ["xrayJson": String(decoding: data, as: UTF8.self)])
    endpoint = URLComponents(string: link)?.host?.trimmingCharacters(
      in: CharacterSet(charactersIn: "[]"))
    let fd = socket
    let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: io)
    source.setEventHandler { [weak self] in self?.receive() }
    source.setCancelHandler { close(fd) }
    reader = source
    source.resume()
    forward(generation)
  }

  private func forward(_ token: Int) {
    packetFlow.readPackets { [weak self] packets, families in
      io.async { [weak self] in
        guard let self, self.socket >= 0, token == self.generation else { return }
        for (packet, family) in zip(packets, families) {
          var prefix = family.uint32Value.bigEndian
          var frame = Data(bytes: &prefix, count: 4)
          frame.append(packet)
          let count = frame.withUnsafeBytes { send(self.socket, $0.baseAddress, $0.count, 0) }
          if count > 4 { self.up += Int64(count - 4) }
          if count < 0 && errno != EAGAIN && errno != ENOBUFS {
            self.cancelTunnelWithError(TunnelError.packet)
            return
          }
        }
        self.forward(token)
      }
    }
  }

  private func receive() {
    var buffer = [UInt8](repeating: 0, count: 65540)
    var packets = [Data]()
    var families = [NSNumber]()
    for _ in 0..<32 {
      let count = buffer.withUnsafeMutableBytes { recv(socket, $0.baseAddress, $0.count, 0) }
      if count <= 4 { break }
      let family = Int32(buffer[3])
      if family == AF_INET || family == AF_INET6 {
        down += Int64(count - 4)
        packets.append(Data(buffer[4..<count]))
        families.append(NSNumber(value: family))
      }
    }
    if !packets.isEmpty { packetFlow.writePackets(packets, withProtocols: families) }
  }
  override func handleAppMessage(_ messageData: Data, completionHandler: ((Data?) -> Void)? = nil) {
    io.async {
      if messageData == Data([2]) {
        completionHandler?(self.endpoint?.data(using: .utf8))
        return
      }
      completionHandler?(try? JSONEncoder().encode([self.down, self.up]))
    }
  }
  private func shutdown() {
    generation += 1
    endpoint = nil
    if let reader { reader.cancel() } else if socket >= 0 { close(socket) }
    reader = nil
    socket = -1
    _ = try? invoke("stopXray")
  }
  override func stopTunnel(
    with reason: NEProviderStopReason, completionHandler: @escaping () -> Void
  ) {
    io.async {
      self.shutdown()
      completionHandler()
    }
  }
}
