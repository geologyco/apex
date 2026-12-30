// Measures Apex, Switchblade and Raycast on macOS, once they are installed: see
// README.md. It needs the right to control this Mac, and puts its pictures in
// the folder that it is given.
import Cocoa

let (rounds, opens) = (3, 20)

// Whose helper a process is. Those of a web view are not children of the app.
typealias Responsible = @convention(c) (pid_t) -> pid_t
let responsible = unsafeBitCast(
    dlsym(dlopen(nil, RTLD_NOW), "responsibility_get_pid_responsible_for_pid"), to: Responsible.self)

func seconds() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e9 }

func wait(_ limit: Double, until done: () -> Bool) -> Double? {
    let start = seconds()
    while !done() {
        if seconds() - start > limit { return nil }
        usleep(200)
    }
    return seconds() - start
}

func press(_ key: CGKeyCode, _ flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: key, keyDown: down)!
        event.flags = flags
        event.post(tap: .cghidEventTap)
    }
}

func run(_ program: String, _ arguments: String...) -> String {
    let (process, output) = (Process(), Pipe())
    process.executableURL = URL(fileURLWithPath: program)
    process.arguments = arguments
    process.standardOutput = output
    try! process.run()
    let text = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    process.waitUntilExit()
    return text
}

final class Launcher {
    let name, home: String
    /// What opens it, together with the space bar.
    let hotkey: CGEventFlags
    var times: [Double?] = []
    var (memory, processes, rest) = (0.0, 0, 0.0)
    /// It, and every process that is there for it.
    private var pids: Set<pid_t> = []

    init(_ name: String, _ hotkey: CGEventFlags) {
        (self.name, self.hotkey, home) = (name, hotkey, "/Applications/\(name).app")
    }

    func look() {
        var all = [pid_t](repeating: 0, count: 8192)
        all.removeLast(all.count - Int(proc_listallpids(&all, 8192 * 4)))
        var path = [CChar](repeating: 0, count: 4096)
        let own = Set(all.filter { proc_pidpath($0, &path, 4096) > 0 && String(cString: path).hasPrefix(home + "/") })
        pids = Set(all.filter { $0 > 0 && (own.contains($0) || own.contains(responsible($0))) })
    }

    func start() {
        // Which Switchblade takes for starting hidden, as the others do.
        _ = run("/usr/bin/open", "-g", home, "--args", "--background")
        sleep(20)
        look()
    }

    func stop() {
        look()
        for pid in pids { kill(pid, SIGKILL) }
        sleep(3)
    }

    /// Whether there is a window of it to see.
    private var isUp: Bool {
        let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
        return (windows as? [[String: Any]] ?? []).contains { window in
            guard let owner = window[kCGWindowOwnerPID as String] as? pid_t, pids.contains(owner),
                let alpha = window[kCGWindowAlpha as String] as? Double, alpha > 0.01,
                let size = window[kCGWindowBounds as String] as? [String: Double]
            else { return false }
            return size["Width"]! >= 400 && size["Height"]! >= 50
        }
    }

    private func close() {
        for _ in 0..<4 where isUp {
            press(53)
            _ = wait(0.8) { !isUp }
        }
    }

    /// From the hotkey to a window, in ms.
    func open(typing: Bool) -> Double? {
        close()
        guard !isUp else { return nil }
        press(49, hotkey)
        let time = wait(3) { isUp }
        usleep(500_000)
        if typing { for letter in [1, 14, 17] as [CGKeyCode] { press(letter); usleep(60_000) } }
        close()
        usleep(.random(in: 500_000...900_000))
        return time.map { $0 * 1000 }
    }

    /// The seconds that a processor has worked for it, and what Activity
    /// Monitor calls its memory, in MB.
    func usage() -> (cpu: Double, memory: Double) {
        look()
        var base = mach_timebase_info_data_t()
        mach_timebase_info(&base)
        var (ticks, bytes) = (0.0, 0.0)
        for pid in pids {
            var info = rusage_info_v4()
            _ = withUnsafeMutablePointer(to: &info) {
                $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) }
            }
            ticks += Double(info.ri_user_time + info.ri_system_time)
            bytes += Double(info.ri_phys_footprint)
        }
        return (ticks * Double(base.numer) / Double(base.denom) / 1e9, bytes / 1e6)
    }

    func measureRest() {
        sleep(30)
        let before = usage()
        sleep(180)
        let after = usage()
        (memory, processes, rest) = (after.memory, pids.count, (after.cpu - before.cpu) / 180 * 100)
    }

    var version: String { NSDictionary(contentsOfFile: home + "/Contents/Info.plist")?["CFBundleShortVersionString"] as? String ?? "?" }
    var disk: Double { Double(run("/usr/bin/du", "-sk", home).split(separator: "\t")[0])! * 1024 / 1e6 }
}

/// Go through Raycast's welcome, by the buttons that set nothing up, until its
/// hotkey opens it. Before that it opens Spotlight.
func welcome(_ raycast: Launcher) {
    func get(_ what: String, of element: AXUIElement) -> AnyObject? {
        var value: AnyObject?
        AXUIElementCopyAttributeValue(element, what as CFString, &value)
        return value
    }
    func button(_ name: String, in element: AXUIElement) -> AXUIElement? {
        if (get(kAXTitleAttribute, of: element) as? String)?.hasPrefix(name) == true, get(kAXRoleAttribute, of: element) as? String == kAXButtonRole {
            return element
        }
        return (get(kAXChildrenAttribute, of: element) as? [AXUIElement])?.lazy.compactMap { button(name, in: $0) }.first
    }
    for _ in 1...3 {
        _ = run("/usr/bin/open", raycast.home)
        sleep(20)
        guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: "com.raycast.macos").first else { continue }
        for name in ["Get Started", "Continue", "Maybe Later", "Go to launch", "Open Raycast"] {
            // A page comes when it is ready.
            _ = wait(60) {
                usleep(500_000)
                guard let next = button(name, in: AXUIElementCreateApplication(app.processIdentifier)) else { return false }
                return AXUIElementPerformAction(next, kAXPressAction as CFString) == .success
            }
            sleep(3)
        }
        raycast.stop()
        raycast.start()
        let opens = raycast.open(typing: false) != nil
        raycast.stop()
        if opens { return }
    }
}

let launchers = [Launcher("Apex", .maskAlternate), Launcher("Switchblade", .maskAlternate), Launcher("Raycast", .maskCommand)]
welcome(launchers[2])
let versions = launchers.map(\.version)
for round in 1...rounds {
    for launcher in launchers {
        launcher.start()
        // Now and then with a search, as a person would.
        for i in 1...opens { launcher.times.append(launcher.open(typing: i % 5 == 0)) }
        if round == rounds {
            launcher.measureRest()
            press(49, launcher.hotkey)
            sleep(1)
            _ = run("/usr/sbin/screencapture", "-x", "\(CommandLine.arguments[1])/\(launcher.name).png")
        }
        launcher.stop()
    }
}

print("| | Version | Hotkey to window | 19 of 20 within | Memory while hidden | Processes | Processor at rest | On disk |")
print("|---|---|---|---|---|---|---|---|")
for l in launchers {
    let times = l.times.compactMap { $0 }.sorted()
    guard !times.isEmpty else { print("\(l.name) did not open"); exit(1) }
    let (middle, most) = (times[times.count / 2], times[times.count * 19 / 20])
    print(String(format: "| \(l.name) | \(l.version) | %.1f ms | %.1f ms | %.1f MB | \(l.processes) | %.3f %% | %.1f MB |", middle, most, l.memory, l.rest, l.disk))
}
for l in launchers {
    let times = l.times.compactMap { $0 }.sorted()
    print("\n\(l.name), \(times.count) of \(l.times.count) opens: " + times.map { String(format: "%.1f", $0) }.joined(separator: " "))
}
for (l, version) in zip(launchers, versions) where l.version != version {
    print("\n\(l.name) was \(version) at first, so these numbers mix two of its versions")
    exit(1)
}
