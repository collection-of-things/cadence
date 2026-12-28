// music-bridge: drives Apple's Music app and hands its sound to Cadence.
//
// Music does the playing, so Apple Music streams at the quality chosen in Music's own settings, lossless
// included. A process tap mutes Music at the speakers and gives us the samples instead. Nothing here
// touches the stream or its keys, and no audio is ever written to disk.
//
// stdin:  one JSON command per line, `{"id":1,"cmd":"play","song":"1450695739","session":3,...}`
// stdout: frames of [kind: u8][length: u32 LE][payload]
//   'J'  JSON: `{"ev":"reply","id":1}` or an event
//   'A'  audio: [session: u32][rate: u32][first frame: u64][stereo f32 …], all little endian
//
// The process ends when stdin closes, and leaves Music paused, so a crash in Cadence cannot leave Music
// playing out loud.

import AppKit
import AudioToolbox
import CoreAudio
import Foundation

let musicBundle = "com.apple.Music"

// MARK: - Output

let outQueue = DispatchQueue(label: "out")

func send(_ kind: Character, _ payload: Data) {
    outQueue.async {
        var head = Data([kind.asciiValue!])
        withUnsafeBytes(of: UInt32(payload.count).littleEndian) { head.append(contentsOf: $0) }
        write(head + payload)
    }
}

func write(_ data: Data) {
    data.withUnsafeBytes { raw in
        var at = 0
        while at < raw.count {
            let n = Foundation.write(1, raw.baseAddress! + at, raw.count - at)
            if n < 0 && errno == EINTR { continue }
            if n <= 0 { exit(0) }
            at += n
        }
    }
}

func event(_ name: String, _ fields: [String: Any] = [:]) {
    var fields = fields
    fields["ev"] = name
    if let data = try? JSONSerialization.data(withJSONObject: fields) { send("J", data) }
}

func note(_ text: String) { FileHandle.standardError.write(Data("[music-bridge] \(text)\n".utf8)) }

struct Failure: Error {
    let message: String
    var code = "music-app"
}

// MARK: - Core Audio

// Checks build this file with FAKE_MUSIC and a Music of their own, `fake-music.swift`, in place of what is left out then.
#if !FAKE_MUSIC

let system = AudioObjectID(kAudioObjectSystemObject)

func address(_ selector: AudioObjectPropertySelector, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
}

func read<T>(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, _ initial: T, _ scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal) -> T? {
    var at = address(selector, scope), value = initial, size = UInt32(MemoryLayout<T>.size)
    return withUnsafeMutablePointer(to: &value) { AudioObjectGetPropertyData(object, &at, 0, nil, &size, $0) } == noErr ? value : nil
}

func outputDevice() -> AudioObjectID { read(system, kAudioHardwarePropertyDefaultOutputDevice, AudioObjectID(0)) ?? 0 }
func rate(of device: AudioObjectID) -> Double { read(device, kAudioDevicePropertyNominalSampleRate, 0.0) ?? 0 }

func uid(of device: AudioObjectID) -> String? {
    var at = address(kAudioDevicePropertyDeviceUID), size = UInt32(MemoryLayout<CFString?>.size)
    var value: Unmanaged<CFString>?
    guard AudioObjectGetPropertyData(device, &at, 0, nil, &size, &value) == noErr else { return nil }
    return value?.takeRetainedValue() as String?
}

func rates(of device: AudioObjectID) -> [AudioValueRange] {
    var at = address(kAudioDevicePropertyAvailableNominalSampleRates), size: UInt32 = 0
    guard AudioObjectGetPropertyDataSize(device, &at, 0, nil, &size) == noErr else { return [] }
    var list = [AudioValueRange](repeating: AudioValueRange(), count: Int(size) / MemoryLayout<AudioValueRange>.size)
    return AudioObjectGetPropertyData(device, &at, 0, nil, &size, &list) == noErr ? list : []
}

func isWireless(_ device: AudioObjectID) -> Bool {
    let transport = read(device, kAudioDevicePropertyTransportType, UInt32(0)) ?? 0
    return [kAudioDeviceTransportTypeBluetooth, kAudioDeviceTransportTypeBluetoothLE, kAudioDeviceTransportTypeAirPlay].contains(transport)
}

/// The tap on Music: mutes it at the speakers for as long as it exists and delivers its samples.
final class Tap {
    private(set) var id = AudioObjectID(0)
    private var device = AudioObjectID(0)
    private var proc: AudioDeviceIOProcID?
    let rate: UInt32
    let output: AudioObjectID

    init(deliver: @escaping (UnsafePointer<Float>, Int, UInt64) -> Void, queue: DispatchQueue) throws {
        output = outputDevice()
        let description = CATapDescription()
        if let pid = ProcessInfo.processInfo.environment["MUSIC_BRIDGE_TEST_PID"].flatMap(Int32.init) {
            var at = address(kAudioHardwarePropertyTranslatePIDToProcessObject), pid = pid
            var object = AudioObjectID(0), size = UInt32(4)
            AudioObjectGetPropertyData(system, &at, 4, &pid, &size, &object)
            description.processes = [object]
        } else {
            // By name, so the tap also covers a Music that starts or restarts later.
            description.bundleIDs = [musicBundle]
            description.isProcessRestoreEnabled = true
        }
        description.uuid = UUID()
        description.name = "Cadence"
        description.isPrivate = true
        description.isExclusive = false
        description.isMono = false
        // The device's own stream, so samples arrive as Music sends them, at the device's rate. A mixdown
        // always comes at 48 kHz: right for wireless outputs only, whose calls drop them to 16 kHz.
        let exact = !isWireless(output)
        description.isMixdown = !exact
        if exact {
            description.deviceUID = uid(of: output)
            description.stream = 0
        }
        description.muteBehavior = .muted
        var status = AudioHardwareCreateProcessTap(description, &id)
        guard status == noErr else {
            throw Failure(message: "macOS did not let Cadence receive Music's sound (\(status)).", code: "capture-denied")
        }
        guard let format = read(id, kAudioTapPropertyFormat, AudioStreamBasicDescription()), format.mChannelsPerFrame == 2,
              format.mFormatFlags & kAudioFormatFlagIsFloat != 0 else {
            AudioHardwareDestroyProcessTap(id)
            throw Failure(message: "Music's sound arrived in an unexpected format.")
        }
        rate = UInt32(format.mSampleRate)
        let split = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0
        let settings: [String: Any] = [
            kAudioAggregateDeviceNameKey: "Cadence",
            kAudioAggregateDeviceUIDKey: UUID().uuidString,
            kAudioAggregateDeviceIsPrivateKey: true,
            kAudioAggregateDeviceTapAutoStartKey: false,
            kAudioAggregateDeviceTapListKey: [[kAudioSubTapUIDKey: description.uuid.uuidString, kAudioSubTapDriftCompensationKey: false]],
        ]
        status = AudioHardwareCreateAggregateDevice(settings as CFDictionary, &device)
        if status == noErr {
            var scratch = [Float]()
            status = AudioDeviceCreateIOProcIDWithBlock(&proc, device, queue) { _, input, when, _, _ in
                let buffers = UnsafeMutableAudioBufferListPointer(UnsafeMutablePointer(mutating: input))
                guard let first = buffers.first, let data = first.mData?.assumingMemoryBound(to: Float.self) else { return }
                let host = when.pointee.mHostTime
                if split, buffers.count == 2, let right = buffers[1].mData?.assumingMemoryBound(to: Float.self) {
                    let frames = Int(first.mDataByteSize) / 4
                    if scratch.count < frames * 2 { scratch = [Float](repeating: 0, count: frames * 2) }
                    for i in 0..<frames { scratch[2 * i] = data[i]; scratch[2 * i + 1] = right[i] }
                    scratch.withUnsafeBufferPointer { deliver($0.baseAddress!, frames, host) }
                } else {
                    deliver(data, Int(first.mDataByteSize) / 8, host)
                }
            }
        }
        if status == noErr { status = AudioDeviceStart(device, proc) }
        guard status == noErr else {
            close()
            throw Failure(message: "Cadence could not listen to Music (\(status)).")
        }
    }

    func close() {
        if let proc { AudioDeviceStop(device, proc); AudioDeviceDestroyIOProcID(device, proc) }
        if device != 0 { AudioHardwareDestroyAggregateDevice(device) }
        if id != 0 { AudioHardwareDestroyProcessTap(id) }
        proc = nil; device = 0; id = 0
    }
}

// MARK: - Permissions

/// The two things macOS asks the listener about. Without the first the player API refuses everything, and without
/// the second the tap delivers silence and no error, so both are settled before a song starts. There is no public
/// way to ask for the second. The app's Info.plist must explain each, or macOS ends this process.
enum Permission: String {
    case music = "kTCCServiceMediaLibrary"
    case sound = "kTCCServiceAudioCapture"

    private typealias Preflight = @convention(c) (CFString, CFDictionary?) -> Int32
    private typealias Request = @convention(c) (CFString, CFDictionary?, @escaping @convention(block) (Bool) -> Void) -> Void

    /// What was granted while this process runs stays granted.
    @MainActor private static var granted = Set<String>()

    @MainActor func ask() async throws {
        if Self.granted.contains(rawValue) { return }
        try await request()
        Self.granted.insert(rawValue)
    }

    private func request() async throws {
        guard let library = dlopen("/System/Library/PrivateFrameworks/TCC.framework/TCC", RTLD_NOW),
              let preflight = dlsym(library, "TCCAccessPreflight"), let request = dlsym(library, "TCCAccessRequest") else { return }
        if unsafeBitCast(preflight, to: Preflight.self)(rawValue as CFString, nil) == 0 { return }
        let ask = unsafeBitCast(request, to: Request.self), service = rawValue
        if await withCheckedContinuation({ answer in ask(service as CFString, nil) { answer.resume(returning: $0) } }) { return }
        throw switch self {
        case .music: Failure(message: "Lossless needs access to Apple Music. Allow it in System Settings, Privacy & Security, Media & Apple Music.", code: "permission")
        case .sound: Failure(message: "Lossless needs access to Music's sound. Allow it in System Settings, Privacy & Security, Screen & System Audio Recording.", code: "permission")
        }
    }
}

// MARK: - Music

/// `MPMusicPlayerController.systemMusicPlayer`: Apple's player API that queues catalog songs in the Music
/// app by ID. The macOS headers offer it to iPad apps only, so it is looked up by name.
struct MusicPlayer {
    private let player: NSObject

    init() throws {
        // Looking the class up by name does not make the linker bring its framework in.
        dlopen("/System/Library/Frameworks/MediaPlayer.framework/MediaPlayer", RTLD_NOW)
        let get = NSSelectorFromString("systemMusicPlayer")
        guard let type = NSClassFromString("MPMusicPlayerController") as? NSObject.Type, type.responds(to: get),
              let player = type.perform(get)?.takeUnretainedValue() as? NSObject,
              player.responds(to: NSSelectorFromString("setQueueWithStoreIDs:")) else {
            throw Failure(message: "This macOS no longer lets apps queue songs in Music.")
        }
        self.player = player
        // Without it the position stays where it was at the last command.
        _ = player.perform(NSSelectorFromString("beginGeneratingPlaybackNotifications"))
    }

    func setQueue(_ song: String) { _ = player.perform(NSSelectorFromString("setQueueWithStoreIDs:"), with: [song] as NSArray) }
    func play() { _ = player.perform(NSSelectorFromString("play")) }
    func pause() { _ = player.perform(NSSelectorFromString("pause")) }
    func stop() { _ = player.perform(NSSelectorFromString("stop")) }

    private func descriptor(_ song: String) -> NSObject? {
        guard let type = NSClassFromString("MPMusicPlayerStoreQueueDescriptor") as? NSObject.Type else { return nil }
        return type.init().perform(NSSelectorFromString("initWithStoreIDs:"), with: [song] as NSArray)?.takeUnretainedValue() as? NSObject
    }

    /// Ask for a song from a place in it. Music may ignore the place, so whoever asks looks where it began.
    func setQueue(_ song: String, from seconds: Double) {
        let start = NSSelectorFromString("setStartTime:forItemWithStoreID:"), set = NSSelectorFromString("setQueueWithDescriptor:")
        guard seconds > 0, let descriptor = descriptor(song), descriptor.responds(to: start), player.responds(to: set) else { return setQueue(song) }
        typealias Start = @convention(c) (NSObject, Selector, Double, NSString) -> Void
        unsafeBitCast(descriptor.method(for: start), to: Start.self)(descriptor, start, seconds, song as NSString)
        _ = player.perform(set, with: descriptor)
    }

    /// Put a song right behind the one that plays, before any that were put there earlier.
    func putNext(_ song: String) -> Bool {
        let put = NSSelectorFromString("prependQueueDescriptor:")
        guard player.responds(to: put), let descriptor = descriptor(song) else { return false }
        _ = player.perform(put, with: descriptor)
        return true
    }
    /// Put a song behind everything that is queued.
    func putLast(_ song: String) -> Bool {
        let put = NSSelectorFromString("appendQueueDescriptor:")
        guard player.responds(to: put), let descriptor = descriptor(song) else { return false }
        _ = player.perform(put, with: descriptor)
        return true
    }
    func skip() { _ = player.perform(NSSelectorFromString("skipToNextItem")) }

    /// Seconds into the song.
    var position: Double {
        get { (player.value(forKey: "currentPlaybackTime") as? Double) ?? .nan }
        nonmutating set { player.setValue(newValue, forKey: "currentPlaybackTime") }
    }
    /// 0 stopped, 1 playing, 2 paused.
    var state: Int { (player.value(forKey: "playbackState") as? Int) ?? 0 }
    var repeatMode: Int {
        get { (player.value(forKey: "repeatMode") as? Int) ?? 1 }
        nonmutating set { player.setValue(newValue, forKey: "repeatMode") }
    }
    var shuffleMode: Int {
        get { (player.value(forKey: "shuffleMode") as? Int) ?? 1 }
        nonmutating set { player.setValue(newValue, forKey: "shuffleMode") }
    }
}

/// The Music app itself, as a process.
@MainActor
enum MusicApp {
    static let news: NotificationCenter = DistributedNotificationCenter.default()
    private static var running: NSRunningApplication? { NSRunningApplication.runningApplications(withBundleIdentifier: musicBundle).first }
    static var pid: pid_t? { running?.processIdentifier }

    static func launch() async throws {
        if running != nil { return }
        guard let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: musicBundle) else {
            throw Failure(message: "The Music app is not installed.")
        }
        let how = NSWorkspace.OpenConfiguration()
        how.activates = false
        how.hides = true
        how.addsToRecentItems = false
        // Without a Dock icon, a menu bar or a place in the app switcher. If the user opens Music meanwhile, macOS
        // makes it a normal app again, with its window.
        let options = NSSelectorFromString("_setAdditionalLSOpenOptions:")
        if how.responds(to: options) {
            how.perform(options, with: ["_kLSOpenOptionUIElementLaunchKey": true] as NSDictionary)
        }
        let app = try await NSWorkspace.shared.openApplication(at: url, configuration: how)
        for _ in 0..<100 where !app.isFinishedLaunching { try await Task.sleep(for: .milliseconds(50)) }
    }

    /// Quit the Music that was opened out of sight. One the user has opened is a normal app, and stays.
    static func quitHidden() {
        for app in NSRunningApplication.runningApplications(withBundleIdentifier: musicBundle)
        where app.activationPolicy == .accessory { app.terminate() }
    }

    /// End a Music that never answers, unless somebody hears it.
    static func end() async throws -> Bool {
        guard !isAudible(), let app = running else { return false }
        app.terminate()
        for i in 0..<60 where !app.isTerminated {
            if i == 40 { app.forceTerminate() }
            try await Task.sleep(for: .milliseconds(50))
        }
        return true
    }

    private static func isAudible() -> Bool {
        guard let app = running else { return false }
        var at = address(kAudioHardwarePropertyTranslatePIDToProcessObject), pid = app.processIdentifier
        var object = AudioObjectID(0), size = UInt32(4)
        AudioObjectGetPropertyData(system, &at, 4, &pid, &size, &object)
        return object != 0 && read(object, kAudioProcessPropertyIsRunningOutput, UInt32(0)) == 1
    }

    /// The player API reaches Music through an agent (AMPSystemPlayerAgent), which asks Music once, by a notification,
    /// to connect, and holds every call for up to 10 seconds until it has. A Music that is still starting misses it, so
    /// it is asked again until the first call returns.
    static func knock() -> DispatchSourceTimer {
        let timer = DispatchSource.makeTimerSource(queue: .global())
        timer.schedule(deadline: .now() + 0.3, repeating: 0.25)
        timer.setEventHandler {
            DistributedNotificationCenter.default().postNotificationName(.init("com.apple.AMPSystemPlayer.connectToXPC"), object: nil, userInfo: nil, deliverImmediately: true)
        }
        timer.resume()
        return timer
    }
}
#endif

// MARK: - The sound on its way to Cadence

/// Counts and forwards what the tap delivers, and says which place in the song it is. Everything here runs on `queue`.
final class Feed: @unchecked Sendable {
    enum Gate { case closed, waiting, open, closing }

    let queue = DispatchQueue(label: "tap", qos: .userInteractive)
    private var gate = Gate.closed
    private var session: UInt32 = 0
    private var frames: UInt64 = 0
    private var anchor: (frame: UInt64, host: UInt64)?
    private var silent = 0
    private var rate: UInt32 = 48_000
    /// Silence is let through from then on: longer than Music takes to load, so it is the song's own.
    private var patience: UInt64?
    private var sampled = [Float]()
    private var held = false, dropped = false
    /// The frame at which the song is over, and what to do then.
    private var end: (frame: UInt64, reached: () -> Void)?
    /// The latest place in the song that is known: later frames are counted from it.
    private var known = (frame: 0.0, seconds: 0.0, still: false)
    /// Where Music's clock starts the sound this waits for.
    private var start: (host: Double, seconds: Double)?
    /// A start at another place than the one asked for.
    private var elsewhere: (host: Double, seconds: Double)?
    private var certain = true, doubtful = false
    /// Music's clock as it runs now.
    private var running: (host: Double, seconds: Double)?
    /// Starts from before this session are news of the one before.
    private var opened = 0.0
    /// Music's clock can be read, so a start waits for its word.
    private var clocked = false
    /// Captures from before the news that the sound has begun.
    private var recent = [(host: UInt64, samples: [Float])]()
    /// How long after the moment Music's clock names a sound is captured, seen at the latest starts.
    private var delays = [Double]()
    private var lastStart: Double?
    private var delay: Double { delays.min() ?? 0 }

    /// Forward what comes from now on as `session`: from the moment Music's clock names, or without one from the
    /// first sound, which is taken for `seconds`.
    /// With `certain` false Music may ignore what it was asked and play on, or elsewhere, and only its clock can tell.
    func open(session: UInt32, at seconds: Double, certain: Bool = true) {
        queue.sync {
            self.certain = certain
            doubtful = false
            self.session = session
            frames = 0
            anchor = nil
            patience = nil
            sampled = []
            end = nil
            held = false
            start = nil
            elsewhere = nil
            running = nil
            opened = hostNow()
            recent = []
            known = (0, seconds, false)
            gate = .waiting
        }
    }

    /// Music says the song plays, which can be seconds before its first sound.
    func begin() { queue.sync { patience = mach_absolute_time() + ticks(8) } }
    /// Go on with the same session after `finish`.
    func reopen() {
        queue.sync {
            // The end of what was paused was still coming, and what follows joins it.
            if case .closing = gate { gate = .open; return }
            guard case .closed = gate else { return }
            gate = .waiting
            start = nil
            elsewhere = nil
            opened = hostNow()
            recent = []
            patience = mach_absolute_time() + ticks(frames == 0 ? 8 : 1)
        }
    }
    func stop(at frame: UInt64?, reached: @escaping () -> Void) { queue.sync { end = frame.map { ($0, reached) } } }

    /// Keep back what comes before `pauseForRate`, and remember whether there was any.
    func hold() { queue.sync { held = true; dropped = start != nil } }
    func missed() -> Bool { queue.sync { dropped } }

    /// Go on after the tap was replaced, from the next sound.
    func pauseForRate() {
        queue.sync {
            known.seconds = seconds(at: Double(frames))
            known.frame = Double(frames)
            held = false
            anchor = nil
            sampled = []
            silent = 0
            start = nil
            recent = []
            if case .open = gate {
                gate = .waiting
                patience = mach_absolute_time() + ticks(3)
                // Music may have played on meanwhile.
                start = running
            }
        }
    }
    /// Forward what is still coming until it falls silent.
    func finish() { queue.sync { if case .open = gate { gate = .closing } else { gate = .closed } } }
    func close() { queue.sync { gate = .closed; anchor = nil } }
    /// Frames of silence the tap has delivered in a row, `nil` once it stopped delivering.
    func silence() -> Int { queue.sync { silent } }

    /// Frames forwarded in this session.
    func extent() -> (frames: UInt64, rate: UInt32) { queue.sync { (frames, rate) } }

    /// The session's frame that was captured at `host`.
    func frame(at host: UInt64) -> (session: UInt32, frame: Double, rate: UInt32)? {
        queue.sync {
            guard case .open = gate, anchor != nil else { return nil }
            return (session, frame(at: Double(host) / ticksPerSecond), rate)
        }
    }
    private func frame(at host: Double) -> Double {
        guard let anchor else { return Double(frames) }
        return Double(anchor.frame) + (host - Double(anchor.host) / ticksPerSecond) * Double(rate)
    }

    /// The place in the song of the latest frame, or of `frame`.
    func place(of frame: Double? = nil) -> Double { queue.sync { seconds(at: frame ?? Double(frames)) } }
    /// The frame at which the song reaches `seconds`.
    func frame(ofPlace seconds: Double) -> Double { queue.sync { known.frame + (seconds - known.seconds) * Double(rate) } }
    private func seconds(at frame: Double) -> Double { known.seconds + (known.still ? 0 : (frame - known.frame) / Double(rate)) }

    /// Music's clock runs from `seconds` at `host`, or stands still there.
    func music(at host: Double, seconds: Double, runs: Bool) {
        queue.sync {
            clocked = true
            if runs { lastStart = host }
            running = runs ? (host, seconds) : nil
            var (frame, seconds) = (frame(at: host + delay), seconds)
            if frame < 0 { seconds -= runs ? frame / Double(rate) : 0; frame = 0 }
            switch gate {
            case .waiting where runs:
                if host < opened - 0.02 { return }
                if abs(seconds - known.seconds) > 1.5 { elsewhere = (host, seconds); return }
                start = (host, seconds)
                if held { dropped = true } else { replay() }
            case .open where anchor != nil:
                // The same clock told again.
                if runs, !known.still, abs(self.seconds(at: frame) - seconds) < 0.003 { return }
                tell(frame, seconds, still: !runs)
            case .closing where !runs: tell(min(Double(frames), frame), seconds, still: true)
            default: break
            }
        }
    }

    /// The next song began at `host` with its place `seconds`. Without Music's clock it began where the last one ended.
    func next(host: Double?, seconds: Double, length: Double, info: [String: Any]) {
        queue.sync {
            guard anchor != nil else { return }
            var first = known.frame + (length - known.seconds) * Double(rate)
            if let host { first = frame(at: host + delay) } else if abs(first - Double(frames)) > Double(rate) * 1.5 { first = Double(frames) }
            known = (max(0, first), seconds, false)
            end = nil
            if let host { running = (host, seconds) }
            var info = info
            info["session"] = session
            info["frame"] = known.frame
            info["rate"] = rate
            info["positionMs"] = seconds * 1000
            event("next", info)
        }
    }

    private func tell(_ frame: Double, _ seconds: Double, still: Bool) {
        known = (frame, seconds, still)
        let place: [String: Any] = ["session": session, "frame": frame, "rate": rate, "positionMs": seconds * 1000, "still": still]
        if verbose { note("place \(place)") }
        event("place", place)
    }

    /// Music has said that it does as asked.
    func isCertain() { queue.sync { certain = true; doubtful = false } }
    func canTellTime() -> Bool { queue.sync { clocked } }
    func clockIsThere() { queue.sync { clocked = true } }
    /// Where Music began instead of the place asked for.
    func misplaced() -> Bool { queue.sync { (elsewhere != nil || doubtful) && start == nil && frames == 0 } }
    func hasBegun() -> Bool { queue.sync { start != nil || frames > 0 } }

    /// Take up what was captured before the news of the start.
    private func replay() {
        let waiting = recent
        recent = []
        for (host, samples) in waiting { samples.withUnsafeBufferPointer { take($0.baseAddress!, samples.count / 2, host) } }
    }

    /// What the latest sound looks like, `nil` without any.
    func exactness() -> Exactness? {
        let samples = queue.sync { () -> [Float] in defer { sampled = [] }; return sampled }
        return samples.count < 4_000 ? nil : Exactness(samples)
    }

    func deliver(_ samples: UnsafePointer<Float>, _ count: Int, _ host: UInt64, _ rate: UInt32) {
        self.rate = rate
        let first = firstSound(samples, count)
        if first >= 0 {
            if silent > Int(rate) / 50, let lastStart {
                let late = Double(host) / ticksPerSecond + Double(first) / Double(rate) - lastStart
                if (-0.06...0.08).contains(late) { delays = delays.suffix(7) + [late] }
            }
            if sampled.count < 16_000 { sampled.append(contentsOf: UnsafeBufferPointer(start: samples, count: count * 2)) }
            silent = 0
        } else {
            silent += count
        }
        if held { if first >= 0 { dropped = true }; return }
        if case .open = gate, let anchor {
            // A cycle the system dropped, on a busy Mac. Its time has passed in the song all the same.
            let lost = Int(frame(at: Double(host) / ticksPerSecond) - Double(frames))
            if anchor.frame < frames, lost > count / 2, lost < Int(rate) * 2 {
                if verbose { note("\(lost) frames were lost") }
                let silence = [Float](repeating: 0, count: lost * 2)
                silence.withUnsafeBufferPointer { forward($0.baseAddress!, lost, host - ticks(Double(lost) / Double(rate))) }
            }
        }
        take(samples, count, host)
    }

    private func firstSound(_ samples: UnsafePointer<Float>, _ count: Int) -> Int {
        for i in 0..<count * 2 where samples[i] != 0 { return i / 2 }
        return -1
    }

    private func take(_ samples: UnsafePointer<Float>, _ count: Int, _ host: UInt64) {
        var skip = 0
        switch gate {
        case .closed: return
        case .waiting:
            if let start {
                skip = Int(((start.host + delay) - Double(host) / ticksPerSecond) * Double(rate))
                if skip >= count { return }
                skip = max(skip, 0)
                self.start = nil
                let late = Double(host) / ticksPerSecond + Double(skip) / Double(rate) - start.host - delay
                tell(Double(frames), start.seconds + max(0, late), still: false)
            } else {
                let first = firstSound(samples, count)
                let waits = patience.map { host < $0 } ?? true
                if clocked, waits {
                    if first < 0 { recent = []; return }
                    recent.append((host, Array(UnsafeBufferPointer(start: samples, count: count * 2))))
                    // The word is 4 ms late at most. With so much sound and none, there will be none.
                    guard Double(recent.count * count) > Double(rate) * 0.3 else { return }
                    if let elsewhere, certain { start = elsewhere } else if certain { clocked = false } else { doubtful = true; recent = []; return }
                    return replay()
                }
                if first < 0, waits { return }
                skip = max(first, 0)
                tell(Double(frames), known.seconds + (Double(frames) - known.frame) / Double(rate), still: false)
            }
            recent = []
            gate = .open
        case .open: break
        case .closing: if firstSound(samples, count) < 0 { gate = .closed; return }
        }
        forward(samples + skip * 2, count - skip, host + ticks(Double(skip) / Double(rate)))
    }

    private func forward(_ samples: UnsafePointer<Float>, _ count: Int, _ host: UInt64) {
        var count = count
        if let end, frames + UInt64(count) >= end.frame {
            count = Int(end.frame > frames ? end.frame - frames : 0)
            gate = .closed
            self.end = nil
            DispatchQueue.main.async(execute: end.reached)
        }
        if count == 0 { return }
        anchor = (frames, host)
        var payload = Data(capacity: 16 + count * 8)
        withUnsafeBytes(of: session.littleEndian) { payload.append(contentsOf: $0) }
        withUnsafeBytes(of: rate.littleEndian) { payload.append(contentsOf: $0) }
        withUnsafeBytes(of: frames.littleEndian) { payload.append(contentsOf: $0) }
        payload.append(UnsafeBufferPointer(start: samples, count: count * 2))
        frames += UInt64(count)
        send("A", payload)
    }
}

/// Whether samples are the lossless original. Music may have turned the whole song down or up by one factor, for Sound
/// Check or its volume slider; the original's steps are then still there, all of them scaled alike.
struct Exactness {
    /// 16 or 24, or 0 when the samples are no multiples of one step: lossy, resampled or mixed.
    var bits = 0
    /// Music's factor in decibels.
    var gain = 0.0

    init(_ samples: [Float]) {
        let values = samples.lazy.map { Double(abs($0)) * 8_388_608 }.filter { $0 > 0 }.sorted()
        guard let least = values.first else { return }
        // Loud passages have few samples near zero, so the quietest may be many steps high.
        for divisor in 1...600 {
            var step = least / Double(divisor)
            // One step of a 24-bit original, or of a 16-bit one.
            let bits = (0.02...2.5).contains(step) ? 24 : (5.12...640).contains(step) ? 16 : 0
            guard bits != 0 else { continue }
            var hits = 0, tried = 0
            // From small to large, each value makes the step more precise for the next.
            for value in values where value < step * 100_000 {
                let count = (value / step).rounded()
                tried += 1
                if abs(value / step - count) < 0.03 { hits += 1; if count > 0 { step = step * 0.5 + value / count * 0.5 } }
                if tried == 40 && hits < 30 { break }
            }
            if tried > 200, Double(hits) > Double(tried) * 0.98 {
                self.bits = bits
                gain = 20 * log10(step / (bits == 24 ? 1 : 256))
                return
            }
        }
    }
}

let ticksPerSecond: Double = {
    var base = mach_timebase_info_data_t()
    mach_timebase_info(&base)
    return 1e9 * Double(base.denom) / Double(base.numer)
}()
func ticks(_ seconds: Double) -> UInt64 { UInt64(max(0, seconds) * ticksPerSecond) }
/// Seconds on the clock that captures and Music's log share.
func hostNow() -> Double { Double(mach_absolute_time()) / ticksPerSecond }

// MARK: - The song's own format

#if !FAKE_MUSIC
/// Follows Music's log, which tells two things that nothing else does.
///
/// The streams it opens: their rate, and only at that rate does the output leave the samples alone. Music gets songs ready
/// in a second player, whose streams are named `RP/XX.2.01` instead of `RP/XX.01`; after a change from one player to
/// the other the names stay as they are, so which one is heard is told by its clock.
///
/// Its clock: which place in the song sounds at which moment, whenever that starts, stops or changes. It arrives 2 to 4 ms
/// after it happened. A song that is only prepared has its start in the future.
///
/// Reading the log needs an administrator's account. Without it songs play at whatever rate the output has, and
/// their place is counted from the first sound.
final class MusicLog {
    enum News {
        case stream(player: String, rate: Double, lossless: Bool)
        /// `host` and `seconds` belong together, from then on or, with `runs` false, until then.
        case clock(player: String, host: Double, seconds: Double, runs: Bool)
    }

    private let process = Process()

    init?(told: @escaping (News) -> Void) {
        let pipe = Pipe()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/log")
        let wanted = ["Creating AudioQueue with format", "adjusting: now mediaTime", "faqrp_timebaseRateChangedCallback", "faqrp_transitionCallback"]
        let any = wanted.map { "eventMessage CONTAINS \"\($0)\"" }.joined(separator: " OR ")
        process.arguments = ["stream", "--style", "compact", "--predicate", "process == \"Music\" AND subsystem == \"com.apple.coremedia\" AND (\(any))"]
        process.standardOutput = pipe
        process.standardError = FileHandle.nullDevice
        var rest = ""
        pipe.fileHandleForReading.readabilityHandler = { handle in
            let data = handle.availableData
            if data.isEmpty { handle.readabilityHandler = nil; return }
            rest += String(decoding: data, as: UTF8.self)
            var lines = rest.components(separatedBy: "\n")
            rest = lines.removeLast()
            for news in lines.compactMap(Self.read) { DispatchQueue.main.async { told(news) } }
        }
        do { try process.run() } catch { return nil }
    }

    static func read(_ line: String) -> News? {
        guard let name = line.firstMatch(of: #/RP\/(\w+)(\.2)?\.\d+\b/#) else { return nil }
        let player = String(name.1) + (name.2.map(String.init) ?? "")
        if let match = line.firstMatch(of: #/Creating AudioQueue with format:'(\w+)'.*sampleRate:(\d+)/#), let rate = Double(match.2) {
            return .stream(player: player, rate: rate, lossless: match.1.hasSuffix("lac"))
        }
        if let match = line.firstMatch(of: #/adjusting: now mediaTime = (-?[\d.]+), hostTime = ([\d.]+), rate = 1/#), let at = Double(match.1), let host = Double(match.2) {
            return .clock(player: player, host: host, seconds: at, runs: true)
        }
        if let match = line.firstMatch(of: #/new rate 0\.0+, current time (-?[\d.]+), current host time ([\d.]+)/#), let at = Double(match.1), let host = Double(match.2) {
            return .clock(player: player, host: host, seconds: at, runs: false)
        }
        if let match = line.firstMatch(of: #/transitionCallback.*rate 1\.0+, media time (-?[\d.]+), source time ([\d.]+)/#), let at = Double(match.1), let host = Double(match.2) {
            return .clock(player: player, host: host, seconds: max(0, at), runs: true)
        }
        return nil
    }

    func close() { if process.isRunning { process.terminate() } }
}

/// Sets the device's rate and waits until it has it.
func setRate(_ wanted: Double, of device: AudioObjectID) async -> Bool {
    var at = address(kAudioDevicePropertyNominalSampleRate), value = wanted
    guard AudioObjectSetPropertyData(device, &at, 0, nil, 8, &value) == noErr else { return false }
    for _ in 0..<100 {
        if rate(of: device) == wanted { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return false
}

/// Gives the device a rate without waiting for it.
func ask(_ rate: Double, of device: AudioObjectID) {
    var at = address(kAudioDevicePropertyNominalSampleRate), value = rate
    AudioObjectSetPropertyData(device, &at, 0, nil, 8, &value)
}
#endif

// MARK: - The conductor

/// Ways of asking Music that save time and were seen to work. One that fails once is not used again by this process: the
/// older way, which is slower, takes its place.
struct Trust {
    /// A song starts at the place asked for with it.
    var place = true
    /// A song can be put behind the current one early.
    var early = true
    /// Music can skip to that one.
    var skip = true
    /// A jump needs no pause before it.
    var jump = true
}

/// What Music says about its song, from the notification it posts on every change.
struct Playing: Equatable {
    var state = "", name = "", artist = "", album = "", total = 0.0

    init(name: String, total: Double) { (state, self.name, self.total) = ("Playing", name, total) }

    init(_ info: [AnyHashable: Any]) {
        state = info["Player State"] as? String ?? ""
        name = info["Name"] as? String ?? ""
        artist = info["Artist"] as? String ?? ""
        album = info["Album"] as? String ?? ""
        total = (info["Total Time"] as? NSNumber)?.doubleValue ?? 0
    }

    /// Whether this can be the song that the catalog calls `other`. Music may write a title its own way.
    func canBe(_ other: Playing) -> Bool {
        func plain(_ title: String) -> String { String(title.lowercased().prefix { $0 != "(" && $0 != "[" }.filter { $0.isLetter || $0.isNumber }) }
        return other.name.isEmpty || plain(name) == plain(other.name) || other.total > 0 && total > 0 && abs(total - other.total) < 1_500
    }

    /// Music first gives a length in whole seconds and corrects it later.
    func isSong(_ other: Playing) -> Bool {
        name == other.name && artist == other.artist && album == other.album && abs(total - other.total) < 1_500
    }
}

@MainActor
final class Conductor {
    private enum Intent { case idle, starting, playing, paused }

    private let feed = Feed()
    private var player: MusicPlayer?
    private var tap: Tap?
    private var intent = Intent.idle
    private var session: UInt32 = 0
    /// Counts commands that start or stop something, so that a slow one notices it was overtaken.
    private var turn = 0
    private var current: Playing?
    /// Until then a new name is late news about the song just started, not the next one.
    private var settled = Date.distantPast
    /// The song Music was asked for, by its ID.
    private var asked = ""
    /// It has made sound since.
    private var loaded = false
    /// The place in the song that was asked for last.
    private var target = 0.0
    private var successor: (song: String, title: String, length: Double)?
    /// The song Music has right behind the one that plays.
    private var placed: String?
    /// The player whose sound is heard, by its name in Music's log.
    private var live = ""
    /// When and where the next song begins, as Music has planned it.
    private var coming: (player: String, host: Double, seconds: Double)?
    private var trust = Trust()
    /// The next song that was announced when Music's plan said so, until Music names it.
    private var announced: Playing?
    private var before: Playing?
    /// The Music that has answered, so that it need not be asked again before each song.
    private var answered: pid_t?
    private var habits: (repeatMode: Int, shuffleMode: Int)?
    private var clock: Timer?
    private var watch: MusicLog?
    /// The rate of the lossless stream Music opened last, when it belongs to the next song.
    private var nextRate: Double?
    /// The output's rate before Cadence changed it, and the one it was given.
    private var borrowed: (device: AudioObjectID, was: Double, now: Double)?
    private var switching = false
    /// The song starts from nothing, so a lossy first stream can still be replaced without a break.
    private var opening = false
    private var offered: (rate: Double, until: Date)?
    /// Looks in a row that found altered samples.
    private var inexact = 0
    private var waiting: ((Playing) -> Void)?
    /// Waits for the lossless version of a song that started lossy.
    private var better: ((Double?) -> Void)?
    private var releaseSoon: DispatchWorkItem?

    init() {
        MusicApp.news.addObserver(forName: .init("com.apple.Music.playerInfo"), object: nil, queue: .main) { [weak self] note in
            let info = note.userInfo ?? [:]
            MainActor.assumeIsolated { self?.changed(Playing(info), info) }
        }
        var at = address(kAudioHardwarePropertyDefaultOutputDevice)
        AudioObjectAddPropertyListenerBlock(system, &at, .main) { [weak self] _, _ in MainActor.assumeIsolated { self?.outputChanged() } }
    }

    // MARK: Commands

    func handle(_ command: [String: Any]) async throws -> [String: Any] {
        let song = command["song"] as? String ?? ""
        let position = (command["positionMs"] as? Double ?? 0) / 1000
        switch command["cmd"] as? String {
        case "play":
            return try await play(song, from: position, session: UInt32(command["session"] as? Int ?? 0))
        case "pause": pause()
        case "resume": try await resume()
        case "seek": try await seek(to: position, session: UInt32(command["session"] as? Int ?? 0))
        case "successor":
            successor = song.isEmpty ? nil : (song, command["title"] as? String ?? "", command["durationMs"] as? Double ?? 0)
            tick()
        case "stop": stop()
        case "release": release()
        case let other: throw Failure(message: "unknown command \(other ?? "")")
        }
        return [:]
    }

    private func play(_ song: String, from position: Double, session: UInt32, again: Bool = false) async throws -> [String: Any] {
        turn += 1
        let mine = turn
        releaseSoon?.cancel()
        opening = false
        better?(nil)
        try await Permission.music.ask()
        try await Permission.sound.ask()
        try check(mine)
        try await MusicApp.launch()
        let player = try await responsivePlayer()
        try check(mine)
        if tap == nil { try openTap() }
        if watch == nil {
            watch = MusicLog { [weak self] news in MainActor.assumeIsolated { self?.heard(news) } }
            // It takes a moment to begin listening, and the song's stream is opened right after `play`.
            try? await Task.sleep(for: .milliseconds(250))
        }
        nextRate = nil
        offered = nil
        try check(mine)
        noteLoaded()
        let isReady = trust.skip && placed == song && intent != .idle && loaded && position <= 0.05
        let expected = Playing(name: successor?.title ?? "", total: successor?.length ?? 0)
        (placed, successor, coming, announced) = (nil, nil, nil, nil)
        if !feed.canTellTime() { await hush(player) }
        try check(mine)
        intent = .starting
        self.session = session
        if habits == nil { habits = (player.repeatMode, player.shuffleMode) }
        let before = song == asked ? nil : current
        asked = song
        target = position
        loaded = false
        // Without Music's clock nothing tells where it began, so it starts at the beginning and jumps.
        let jumps = position > 0.05 && !(trust.place && feed.canTellTime())
        if !jumps { feed.open(session: session, at: position, certain: position <= 0.05 && !isReady) }
        opening = !again
        var playing: Playing?
        if isReady {
            player.skip()
            player.play()
            playing = try? await started(within: 1.2, not: before)
            try check(mine)
            if playing.map({ !$0.canBe(expected) }) ?? true {
                note("Music did not go on to the next song, asking for it")
                trust.skip = false
                playing = nil
                feed.open(session: session, at: position)
            } else {
                feed.isCertain()
            }
        }
        if playing == nil {
            player.setQueue(song, from: jumps ? 0 : position)
            // Repeat and shuffle belong to Cadence's own queue. 1 is off for both.
            if player.repeatMode != 1 { player.repeatMode = 1 }
            if player.shuffleMode != 1 { player.shuffleMode = 1 }
            player.play()
            if position > 0.05, !jumps {
                playing = try? await started(within: 4, not: before)
                try check(mine)
                if playing == nil {
                    note("Music did not take a song with a place, asking without")
                    trust.place = false
                    return try await play(song, from: position, session: session, again: again)
                }
            } else {
                playing = try await started(within: 12, not: before)
            }
        }
        guard let playing else { return [:] }
        try check(mine)
        feed.begin()
        current = playing
        settled = Date() + 2
        let reply: [String: Any] = ["durationMs": playing.total, "title": playing.name]
        if intent == .paused {
            player.pause()
            return reply
        }
        intent = .playing
        if jumps { try await jump(to: position, session: session); return reply }
        startClock()
        if position > 0.05 {
            for _ in 0..<75 where mine == turn && !feed.hasBegun() && !feed.misplaced() { try? await Task.sleep(for: .milliseconds(20)) }
            if mine == turn, intent == .playing, !feed.hasBegun() {
                note("Music did not begin where it was asked to, jumping there")
                trust.place = false
                try await jump(to: position, session: session)
            }
        }
        return reply
    }

    private func pause() {
        guard intent == .playing || intent == .starting else { return }
        intent = .paused
        opening = false
        stopClock()
        feed.finish()
        player?.pause()
    }

    private func resume() async throws {
        guard intent == .paused, let player else { return }
        noteLoaded()
        if !loaded { return try await playAnew(from: target, session: session) }
        intent = .playing
        feed.reopen()
        player.play()
        startClock()
    }

    private func seek(to position: Double, session: UInt32) async throws {
        noteLoaded()
        opening = false
        if !loaded, intent == .playing || intent == .starting { return try await playAnew(from: position, session: session) }
        try await jump(to: position, session: session)
    }

    private func noteLoaded() { if feed.extent().frames > 0 { loaded = true } }

    /// Before the song's first sound Music forgets a position, so it is asked for the song again.
    private func playAnew(from position: Double, session: UInt32, again: Bool = false) async throws {
        let next = successor
        placed = nil
        _ = try await play(asked, from: position, session: session, again: again)
        successor = successor ?? next
    }

    private func jump(to position: Double, session: UInt32, carefully: Bool = false) async throws {
        guard let player, intent == .playing || intent == .paused else { return }
        let resumes = intent == .playing
        turn += 1
        let mine = turn
        stopClock()
        coming = nil
        target = position
        // Music breaks off by itself for a jump. What still comes is told from the new sound by Music's clock.
        let tries = !carefully && trust.jump && feed.canTellTime()
        if !tries { await hush(player) }
        try check(mine)
        self.session = session
        feed.open(session: session, at: position, certain: !tries || !resumes)
        player.position = position
        intent = resumes ? .playing : .paused
        // The end of what was paused may still be on its way.
        guard resumes else { return feed.close() }
        settled = Date() + 2
        player.play()
        feed.begin()
        startClock()
        if tries { Task { await see(mine, to: position) } }
    }

    /// Jump again with a pause before it, when no sound comes from there.
    private func see(_ mine: Int, to position: Double) async {
        for _ in 0..<125 where mine == turn && !feed.hasBegun() && !feed.misplaced() { try? await Task.sleep(for: .milliseconds(20)) }
        guard mine == turn, intent == .playing, !feed.hasBegun() else { return }
        note("Music did not jump, asking again")
        trust.jump = false
        try? await jump(to: position, session: session, carefully: true)
    }

    private func stop() {
        turn += 1
        opening = false
        intent = .idle
        (successor, placed, coming, current) = (nil, nil, nil, nil)
        stopClock()
        feed.close()
        player?.pause()
        let later = DispatchWorkItem { [weak self] in MainActor.assumeIsolated { self?.release() } }
        releaseSoon = later
        DispatchQueue.main.asyncAfter(deadline: .now() + 20, execute: later)
    }

    /// Give Music back as it was: audible, with its own repeat and shuffle, and paused.
    func release() {
        turn += 1
        releaseSoon?.cancel()
        stopClock()
        feed.close()
        if intent != .idle { player?.pause() }
        intent = .idle
        if let habits, let player {
            if player.repeatMode != habits.repeatMode { player.repeatMode = habits.repeatMode }
            if player.shuffleMode != habits.shuffleMode { player.shuffleMode = habits.shuffleMode }
        }
        habits = nil
        tap?.close()
        tap = nil
        watch?.close()
        watch = nil
        if let borrowed, rate(of: borrowed.device) == borrowed.now { ask(borrowed.was, of: borrowed.device) }
        borrowed = nil
    }

    // MARK: Rates

    private func heard(_ news: MusicLog.News) {
        switch news {
        case let .stream(player, rate, lossless): found(rate, lossless, by: player)
        case let .clock(player, host, seconds, runs):
            if verbose { note(String(format: "%@ %@ %.3f at %.3f, now %.3f", player, runs ? "runs from" : "stands at", seconds, host, hostNow())) }
            if !runs {
                if coming?.player == player { coming = nil }
                if player == live { feed.music(at: host, seconds: seconds, runs: false) }
            } else if host > hostNow() + 0.25 {
                coming = (player, host, seconds)
                tick()
                DispatchQueue.main.asyncAfter(deadline: .now() + (host - hostNow())) { [weak self] in
                    MainActor.assumeIsolated { self?.nextIsHere(host) }
                }
            } else {
                live = player
                feed.music(at: host, seconds: seconds, runs: true)
            }
        }
    }

    /// The planned moment has come. Music's own news of the song follows later than Cadence hears it.
    private func nextIsHere(_ host: Double) {
        guard coming?.host == host, intent == .playing, let current, let next = successor, placed == next.song else { return }
        let promised = Playing(name: next.title, total: next.length)
        boundary(promised, after: current)
        announced = promised
    }

    private func found(_ rate: Double, _ lossless: Bool, by player: String) {
        feed.clockIsThere()
        if verbose { note("Music opened a \(lossless ? "lossless" : "lossy") stream: \(rate) Hz, first sound \(feed.extent().frames > 0)") }
        // Another player than the one heard gets the next song ready, and so does the same one late in a song.
        let ahead = intent != .starting && feed.extent().frames > 0 && (player != live || feed.place() > target + 8)
        if ahead {
            if lossless { nextRate = rate }
        } else if opening, !lossless {
            opening = false
            Task { await awaitBetter(turn) }
        } else if let better {
            if lossless { better(rate) }
        } else if lossless {
            opening = false
            if intent == .starting || feed.extent().frames == 0 {
                Task { await follow(rate) }
            } else {
                offered = (rate, Date() + 8)
            }
        }
    }

    /// Until Music knows how fast the network is, it starts a song lossy and joins the lossless version to it a moment
    /// later, with its time-stretcher, so nothing of that song is exact. By then it knows, and the same song asked for
    /// again is lossless from its first sound. The listener hears none of the first try.
    private func awaitBetter(_ mine: Int) async {
        feed.hold()
        let rate = await withCheckedContinuation { (continuation: CheckedContinuation<Double?, Never>) in
            var done = false
            let finish = { [weak self] (rate: Double?) in
                if done { return }
                done = true
                self?.better = nil
                continuation.resume(returning: rate)
            }
            better = finish
            // A song without a lossless version, or a slow network.
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) { MainActor.assumeIsolated { finish(nil) } }
        }
        while mine == turn, intent == .starting { try? await Task.sleep(for: .milliseconds(20)) }
        guard mine == turn, intent == .playing else { return }
        if verbose { note(rate == nil ? "no lossless version came" : "asking for the song again, for its lossless version") }
        if rate != nil {
            try? await playAnew(from: target, session: session, again: true)
        } else {
            try? await jump(to: target, session: session)
        }
    }

    /// Give the output the song's rate. Music rests meanwhile, so nothing of the song is lost.
    private func follow(_ wanted: Double) async {
        offered = nil
        inexact = 0
        guard let output = tap?.output, !switching, intent != .idle, !isWireless(output), rate(of: output) != wanted,
              rates(of: output).contains(where: { $0.mMinimum <= wanted && wanted <= $0.mMaximum }) else { return }
        switching = true
        defer { switching = false }
        let mine = turn, wasPlaying = intent == .playing || intent == .starting
        if verbose { note("the output goes from \(rate(of: output)) to \(wanted) Hz") }
        if borrowed?.device != output { borrowed = (output, rate(of: output), wanted) }
        borrowed?.now = wanted
        // Before its first sound Music is still loading, and a pause then confuses it.
        let loading = feed.extent().frames == 0
        if loading {
            feed.hold()
        } else if wasPlaying {
            player?.pause()
            for _ in 0..<30 where feed.silence() < 1_000 { try? await Task.sleep(for: .milliseconds(10)) }
        }
        let done = await setRate(wanted, of: output)
        if !done { note("the output did not take \(wanted) Hz") }
        let missed = feed.missed()
        retap()
        guard mine == turn, let player else { return }
        if loading {
            if missed { player.position = target }
            return
        }
        // Music joins a better version to the one before with its time-stretcher, and its sound stays altered from
        // there on. A jump makes it start that version by itself.
        let rest = player.position
        if rest.isFinite, rest > 0.05, rest < (current?.total ?? 0) / 1000 - 1 { player.position = rest }
        if wasPlaying, intent == .playing {
            settled = Date() + 2
            player.play()
        }
    }

    /// A tap delivers at the rate the output had when it was made. Frames are counted anew from here.
    private func retap() {
        tap?.close()
        tap = nil
        feed.pauseForRate()
        do { try openTap() } catch { event("failed", ["message": (error as? Failure)?.message ?? "\(error)"]) }
    }

    // MARK: Music

    /// Music can also get stuck so that it never answers, until it is opened anew.
    private func responsivePlayer() async throws -> MusicPlayer {
        let running = MusicApp.pid
        if let player, let running, answered == running { return player }
        let knocking = MusicApp.knock()
        defer { knocking.cancel() }
        let player = try self.player ?? MusicPlayer()
        self.player = player
        if await answers(player) { answered = running; return player }
        note("Music does not answer, opening it anew")
        guard try await MusicApp.end() else { throw Failure(message: "The Music app does not respond. Quit it and try again.") }
        try await MusicApp.launch()
        let fresh = try MusicPlayer()
        self.player = fresh
        guard await answers(fresh) else { throw Failure(message: "The Music app does not respond. Quit it and try again.") }
        answered = MusicApp.pid
        return fresh
    }

    private func answers(_ player: MusicPlayer) async -> Bool {
        return await withCheckedContinuation { continuation in
            var done = false
            let finish = { (answer: Bool) in
                if done { return }
                done = true
                continuation.resume(returning: answer)
            }
            DispatchQueue.global().async {
                _ = player.state
                DispatchQueue.main.async { finish(true) }
            }
            // Longer than the agent waits.
            DispatchQueue.main.asyncAfter(deadline: .now() + 11) { finish(false) }
        }
    }

    private func openTap() throws {
        let feed = feed
        var rate: UInt32 = 48_000
        let tap = try Tap(deliver: { feed.deliver($0, $1, $2, rate) }, queue: feed.queue)
        feed.queue.sync { rate = tap.rate }
        self.tap = tap
        event("output", ["rate": tap.rate, "wireless": isWireless(tap.output)])
    }

    /// Pause Music and wait until its last sound has come through, so none of it is taken for the next one.
    private func hush(_ player: MusicPlayer) async {
        feed.close()
        guard player.state == 1 else { return }
        intent = .starting
        player.pause()
        for _ in 0..<30 {
            try? await Task.sleep(for: .milliseconds(10))
            if feed.silence() > 1_000 { return }
        }
    }

    private func check(_ mine: Int) throws {
        if mine != turn { throw Failure(message: "overtaken", code: "overtaken") }
    }

    /// Music's word that the song plays. News about `old`, the song before it, may still be on its way.
    private func started(within seconds: Double, not old: Playing?) async throws -> Playing {
        let asked = Date()

        return try await withCheckedThrowingContinuation { continuation in
            var done = false
            waiting = { playing in
                guard !done, old.map({ !playing.isSong($0) }) ?? true || Date().timeIntervalSince(asked) > 2 else { return }
                done = true
                self.waiting = nil
                continuation.resume(returning: playing)
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + seconds) {
                guard !done else { return }
                done = true
                self.waiting = nil
                self.answered = nil
                continuation.resume(throwing: Failure(message: "The Music app did not start the song. Open Music and check that it is signed in to Apple Music."))
            }
        }
    }

    private func changed(_ now: Playing, _ info: [AnyHashable: Any]) {
        if verbose { note("playerInfo \(info) position \(player?.position ?? -1)") }
        // While a song loads, Music says it plays before it says what.
        if now.state == "Playing", now.name.isEmpty { return }
        switch intent {
        case .idle:
            // The listener uses Music itself: do not keep it muted.
            if now.state == "Playing", tap != nil { release() }
        case .starting:
            if now.state == "Playing" { waiting?(now) }
        case .playing, .paused:
            guard let current else { return }
            if now.state == "Playing", let promised = announced {
                // Late news of the song before.
                if let before, now.isSong(before) { return }
                announced = nil
                if now.canBe(promised) { self.current = now; return }
                note("Music went on with another song than the next")
                trust.early = false
                turn += 1
                intent = .paused
                player?.pause()
                stopClock()
                feed.close()
                event("wrong", ["session": session])
            } else if now.state == "Playing", !now.isSong(current) {
                if let next = successor, placed == next.song, Date() >= settled, now.canBe(Playing(name: next.title, total: next.length)) {
                    boundary(now, after: current)
                } else if Date() < settled {
                    self.current = now
                } else {
                    // Music went on by itself, with Autoplay or a song Cadence has dropped since.
                    if successor != nil, placed == successor?.song { trust.early = false }
                    ended()
                }
            } else if intent == .playing, now.state == "Stopped" {
                if feed.extent().frames > 0, feed.place() > current.total / 1000 - 3 { ended() } else { Task { await confirmStop(turn) } }
            } else if intent == .playing, now.state == "Paused" {
                Task { await confirmPause(turn) }
            } else if now.state == "Playing", now.total > 0 {
                self.current = now
            }
        }
    }

    /// Whether the listener paused in Music itself. The news is often late, about a pause that is over, and Music
    /// also counts as paused while it loads.
    private func confirmPause(_ mine: Int) async {
        try? await Task.sleep(for: .seconds(max(0.4, settled.timeIntervalSinceNow)))
        for _ in 0..<3 {
            guard mine == turn, intent == .playing, !switching, let player, player.state != 1 else { return }
            try? await Task.sleep(for: .milliseconds(250))
        }
        guard mine == turn, intent == .playing else { return }
        intent = .paused
        stopClock()
        feed.finish()
        event("paused", ["session": session])
    }

    /// Music also stops for a moment while it takes a new queue.
    private func confirmStop(_ mine: Int) async {
        for _ in 0..<6 {
            try? await Task.sleep(for: .milliseconds(200))
            guard mine == turn, intent == .playing, let player, player.state == 0 else { return }
        }
        ended()
    }

    /// The next song has begun.
    private func boundary(_ now: Playing, after old: Playing) {
        guard let next = successor else { return }
        let plan = coming.flatMap { abs($0.host - hostNow()) < 12 ? $0 : nil }
        if let plan { live = plan.player }
        before = old
        (current, asked, target) = (now, next.song, plan?.seconds ?? 0)
        (successor, placed, coming) = (nil, nil, nil)
        settled = Date() + 3
        feed.next(host: plan?.host, seconds: target, length: old.total / 1000, info: ["durationMs": now.total, "title": now.name])
        if let rate = nextRate { nextRate = nil; Task { await follow(rate) } }
    }

    private func ended() {
        turn += 1
        intent = .idle
        successor = nil
        current = nil
        stopClock()
        feed.close()
        player?.pause()
        event("ended", ["session": session])
        stop()
    }

    // MARK: The clock

    /// Once a second: is the next song in place, and are the samples exact.
    private func startClock() {
        stopClock()
        let timer = Timer(timeInterval: 1, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.tick() } }
        RunLoop.main.add(timer, forMode: .common)
        clock = timer
        for delay in [0.15, 0.4] { DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self] in self?.tick() } }
    }

    private func stopClock() { clock?.invalidate(); clock = nil }

    private func tick() {
        if let tap, !switching, rate(of: tap.output) != 0, !isWireless(tap.output), UInt32(rate(of: tap.output)) != tap.rate { retap() }
        guard intent == .playing, let player, let current, let at = feed.frame(at: mach_absolute_time()) else { return }
        let position = feed.place(of: at.frame)
        // Early, so that Next finds it ready, but not while Music still loads this one.
        let nearEnd = position > current.total / 1000 - 15
        if let next = successor, placed != next.song, current.total > 0, nearEnd || trust.early && position > target + 3 {
            if trust.early ? player.putNext(next.song) : player.putLast(next.song) { placed = next.song; coming = nil }
        }
        // Music goes on with a song of its own choice before it says so. Its first word on the length is in whole seconds.
        // It plans the next song seconds ahead, so without a plan it has none, whatever it was asked.
        let length = current.total / 1000, slack = length == length.rounded() ? 1 : 0.06, mine = turn
        let isPlaced = successor != nil && placed == successor?.song
        let last = feed.frame(ofPlace: length + slack), goesOn = isPlaced && (coming != nil || !feed.canTellTime())
        feed.stop(at: goesOn || length <= 0 || last < at.frame ? nil : UInt64(last)) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.turn == mine, self.intent == .playing else { return }
                if isPlaced { note("Music has no next song"); self.trust.early = false }
                self.ended()
            }
        }
        var fields: [String: Any] = ["session": at.session, "rate": at.rate]
        if let exact = feed.exactness() {
            fields["exactBits"] = exact.bits
            // The first second does not count: Music fades in.
            inexact = exact.bits == 0 && position - target > 1.2 ? inexact + 1 : 0
            if inexact >= 2, let offered, offered.until > Date() { Task { await follow(offered.rate) } }
            if exact.bits != 0 { fields["gainDb"] = (exact.gain * 100).rounded() / 100 }
        }
        if verbose { note("clock \(fields) place \(position)") }
        event("clock", fields)
    }

    private func outputChanged() {
        guard let old = tap?.output, old != outputDevice() else { return }
        if intent == .idle { tap?.close(); tap = nil } else { retap() }
    }
}

let verbose = ProcessInfo.processInfo.environment["MUSIC_BRIDGE_LOG"] != nil
let conductor = MainActor.assumeIsolated { Conductor() }

func quit() -> Never {
    MainActor.assumeIsolated { conductor.release(); MusicApp.quitHidden() }
    exit(0)
}

nonisolated(unsafe) var signals: [DispatchSourceSignal] = []
for number in [SIGTERM, SIGINT] {
    signal(number, SIG_IGN)
    let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
    source.setEventHandler { quit() }
    source.resume()
    signals.append(source)
}
signal(SIGPIPE, SIG_IGN)

Thread.detachNewThread {
    while let line = readLine() {
        guard let command = (try? JSONSerialization.jsonObject(with: Data(line.utf8))) as? [String: Any] else { continue }
        DispatchQueue.main.async {
            Task { @MainActor in
                let id = command["id"] ?? NSNull()
                do {
                    var reply = try await conductor.handle(command)
                    reply["id"] = id
                    event("reply", reply)
                } catch {
                    let failure = error as? Failure ?? Failure(message: error.localizedDescription)
                    event("reply", ["id": id, "error": failure.message, "code": failure.code])
                }
            }
        }
    }
    DispatchQueue.main.async { quit() }
}
RunLoop.main.run()
