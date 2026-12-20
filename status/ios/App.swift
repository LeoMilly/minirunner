import SwiftUI

@main struct MiniStatus: App {
    var body: some Scene { WindowGroup { Dashboard() } }
}

struct Dashboard: View {
    @AppStorage("host") var host = ""
    @AppStorage("lastCheck") var lastCheck = 0
    @State private var reading: Reading?
    @State private var note = "Unknown"
    @State private var checking = false

    var body: some View {
        NavigationStack {
            List {
                Section("Private Mac hostname") {
                    TextField("mac.tailnet.ts.net", text: $host)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().disabled(checking)
                        .onChange(of: host) { reading = nil; lastCheck = 0; note = "Unknown" }
                    Button(checking ? "Checking…" : "Refresh") {
                        checking = true
                        Task {
                            defer { checking = false }
                            do {
                                let value = try await Reading.fetch(host)
                                reading = value
                                lastCheck = value.checked
                                note = "Responded"
                            } catch {
                                reading = nil
                                switch error {
                                case Reading.Failure.invalid: note = "Enter a full .ts.net name without https://"
                                case Reading.Failure.denied: note = "Access denied"
                                default: note = "Unreachable · runner unknown"
                                }
                            }
                        }
                    }.disabled(checking)
                }
                TimelineView(.periodic(from: .now, by: 15)) { tick in
                    VStack(alignment: .leading, spacing: 12) {
                        let stale = reading.map { tick.date.timeIntervalSince($0.lastCheck) > 120 } ?? false
                        Text("Mac mini").font(.headline)
                        Text(stale ? "Stale · refresh to check" : note).foregroundStyle(.secondary)
                        if lastCheck > 0 {
                            Text("Last response · " + Date(timeIntervalSince1970: Double(lastCheck)).formatted())
                        }
                        if let r = reading, !stale { Text(r.hostLine).monospacedDigit() }
                        Divider()
                        Text("MiniRunner").font(.headline)
                        Text(reading?.summary(now: tick.date) ?? "Unknown")
                        ForEach(reading?.providerLines(now: tick.date) ?? [], id: \.self) { line in
                            Text(line).monospacedDigit()
                        }
                        if let r = reading, let sample = r.sample {
                            Text("Sample · " + Date(timeIntervalSince1970: Double(sample)).formatted())
                            if let cpu = r.cpu, let memory = r.memory, tick.date.timeIntervalSince1970 - Double(sample) <= 120 {
                                Text("CPU \(cpu)% · RAM \(memory)%").monospacedDigit()
                            }
                        }
                    }.padding(.vertical, 8)
                }
                Text("To configure the Home Screen widget, edit the widget and enter the same hostname. Updates are periodic.").font(.footnote)
            }.navigationTitle("MiniRunner")
        }
    }
}
