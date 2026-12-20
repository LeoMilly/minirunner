import AppIntents
import WidgetKit
import SwiftUI

struct HostIntent: WidgetConfigurationIntent {
    static var title: LocalizedStringResource = "Private Mac"
    @Parameter(title: "Mac hostname (name.tailnet.ts.net)") var host: String?
}
struct Entry: TimelineEntry {
    let date: Date
    let reading: Reading?
    let note: String
    let last: Date?
}
struct Provider: AppIntentTimelineProvider {
    func placeholder(in context: Context) -> Entry {
        Entry(date: .now, reading: nil, note: "Edit widget to enter the Mac hostname", last: nil)
    }
    func snapshot(for configuration: HostIntent, in context: Context) async -> Entry { placeholder(in: context) }
    func timeline(for configuration: HostIntent, in context: Context) async -> Timeline<Entry> {
        guard let host = configuration.host, Reading.endpoint(host) != nil else {
            return Timeline(entries: [placeholder(in: context)], policy: .never)
        }
        let key = "last:" + host
        var entries: [Entry]
        do {
            let r = try await Reading.fetch(host)
            UserDefaults.standard.set(r.lastCheck, forKey: key)
            entries = [Entry(date: .now, reading: r, note: "Last report", last: r.lastCheck)]
            let expiry = Date(timeIntervalSince1970: Double(r.sample ?? r.checked) + 121)
            if expiry > .now {
                entries.append(Entry(date: expiry, reading: nil, note: "Stale · refresh in app", last: r.lastCheck))
            }
        } catch {
            let denied = (error as? Reading.Failure) == .denied
            entries = [Entry(date: .now, reading: nil, note: denied ? "Access denied" : "Unreachable · runner unknown",
                             last: UserDefaults.standard.object(forKey: key) as? Date)]
        }
        return Timeline(entries: entries, policy: .after(Date().addingTimeInterval(900)))
    }
}
@main struct StatusWidget: Widget {
    var body: some WidgetConfiguration {
        AppIntentConfiguration(kind: "MiniRunnerStatus", intent: HostIntent.self, provider: Provider()) { entry in
            VStack(alignment: .leading, spacing: 6) {
                Text("Mac mini  /  MiniRunner").font(.headline)
                if let r = entry.reading {
                    Text(r.hostLine)
                    Text(r.summary(now: entry.date)).bold()
                } else { Text(entry.note) }
                if let last = entry.last { Text("Last response · " + last.formatted()).foregroundStyle(.secondary) }
            }.font(.caption).frame(maxWidth: .infinity, alignment: .leading)
             .containerBackground(.fill.tertiary, for: .widget)
        }
        .configurationDisplayName("MiniRunner status")
        .description("Last known Mac and runner status. Tap to open the app.")
        .supportedFamilies([.systemMedium])
    }
}
