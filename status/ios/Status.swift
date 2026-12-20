import Foundation

struct Reading: Codable, Sendable {
    let version, checked, cores, disk: Int
    let load: Double
    let state: String
    let sample, cpu, memory, busy, idle, free, capacity, maximum: Int?
    struct Jobs: Codable, Sendable {
        let running, queued: Int
    }
    let github, blacksmith: Jobs?
    let queueSample, localQueued: Int?

    func providerLines(now: Date) -> [String] {
        guard let sample, sample <= checked, let queueSample, queueSample > 0, queueSample <= sample,
              (0...60).contains(Int(now.timeIntervalSince1970) - queueSample),
              ["monitoring", "paused", "draining", "attention"].contains(state) else { return [] }
        var local: [String] = []
        if let localQueued, (0...100000).contains(localQueued) {
            local.append("Mac · \(localQueued) queued")
        }
        return local + [("GitHub", github), ("Blacksmith", blacksmith)].compactMap { name, jobs in
            guard let jobs, (0...100000).contains(jobs.running),
                  (0...100000).contains(jobs.queued) else { return nil }
            return "\(name) · \(jobs.running) running · \(jobs.queued) queued"
        }
    }

    func summary(now: Date = Date()) -> String {
        guard let sample else { return "Runner unknown" }
        let age = Int(now.timeIntervalSince1970) - sample
        guard age >= -60, age <= 120, let busy, let free, let capacity, let maximum else {
            return "Runner stale"
        }
        let idleText = idle.map { " · \($0) idle" } ?? ""
        return "\(state.capitalized) · \(busy) busy\(idleText) · \(free) free · \(capacity)/\(maximum) limit"
    }

    var hostLine: String { "Load \(load) · \(cores) cores · \(disk) GiB free" }
    var lastCheck: Date { Date(timeIntervalSince1970: Double(checked)) }

    static func endpoint(_ host: String) -> URL? {
        let name = host.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard name.count <= 253,
              name.range(of: #"^[a-z0-9][a-z0-9-]{0,62}\.[a-z0-9][a-z0-9-]{0,62}\.ts\.net$"#,
                         options: .regularExpression) != nil else { return nil }
        return URL(string: "https://\(name)/status")
    }

    enum Failure: Error { case invalid, denied, unavailable }

    static func fetch(_ host: String) async throws -> Reading {
        guard let url = endpoint(host) else { throw Failure.invalid }
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 7)
        request.httpShouldHandleCookies = false
        let session = URLSession(configuration: .ephemeral, delegate: NoRedirects(), delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let (data, response) = try await session.data(for: request)
        guard let http = response as? HTTPURLResponse else { throw Failure.unavailable }
        if http.statusCode == 403 { throw Failure.denied }
        guard http.statusCode == 200, data.count < 8192 else { throw Failure.unavailable }
        let value = try JSONDecoder().decode(Self.self, from: data)
        guard value.version == 1, abs(value.lastCheck.timeIntervalSinceNow) <= 90 else { throw Failure.unavailable }
        return value
    }
}

private final class NoRedirects: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        completionHandler(nil)
    }
}
