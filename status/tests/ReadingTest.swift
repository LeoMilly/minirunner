import Foundation
@main struct CheckReading {
    static func main() throws {
        precondition(Reading.endpoint("mini.example.ts.net")?.absoluteString == "https://mini.example.ts.net/status")
        for host in ["localhost","a.b.ts.net/stop","user@a.b.ts.net","a.b.ts.net.example","https://a.b.ts.net"] {
            precondition(Reading.endpoint(host) == nil)
        }
        let sample = #"{"version":1,"checked":1000,"cores":8,"disk":25,"load":2.5,"state":"paused","sample":950,"busy":2,"free":0,"capacity":2,"maximum":2}"#
        let data = try JSONDecoder().decode(Reading.self, from: Data(sample.utf8))
        precondition(data.summary(now: Date(timeIntervalSince1970: 1000)).contains("2 busy"))
        precondition(data.summary(now: Date(timeIntervalSince1970: 1100)).contains("stale"))
        let hosted = sample.dropLast() + #","idle":0,"queueSample":945,"localQueued":3,"github":{"running":1,"queued":2}}"#
        let extended = try JSONDecoder().decode(Reading.self, from: Data(hosted.utf8))
        precondition(extended.providerLines(now: Date(timeIntervalSince1970: 1000)) == ["Mac · 3 queued", "GitHub · 1 running · 2 queued"])
        precondition(extended.providerLines(now: Date(timeIntervalSince1970: 1006)).isEmpty)
        precondition(extended.summary(now: Date(timeIntervalSince1970: 1000)).contains("0 idle"))
        let empty = #"{"version":1,"checked":1000,"cores":8,"disk":25,"load":2.5,"state":"unknown"}"#
        let unknown = try JSONDecoder().decode(Reading.self, from: Data(empty.utf8))
        precondition(unknown.summary().contains("unknown"))
        print("Apple hostname and freshness tests passed")
    }
}
