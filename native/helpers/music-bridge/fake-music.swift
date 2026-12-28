// A made-up Music for checks of the helper itself: `main.swift` built with FAKE_MUSIC drives this instead of the Music app.
// Its songs sound like those of the flows' stand-in (their level is their place), and it takes as long as Music does.
// FAKE_MUSIC names what it gets wrong: no-place, no-song-with-place, no-skip, skip-elsewhere, no-early, other-next,
// no-jump, no-log. What it is asked is written to $CADENCE_FAKE_MUSIC_LOG as `{"asked": …}`.

import AudioToolbox
import CoreAudio
import Foundation

#if FAKE_MUSIC
let system = AudioObjectID(0)
func address(_ selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress(mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain)
}
func outputDevice() -> AudioObjectID { 1 }
func rate(of device: AudioObjectID) -> Double { 44_100 }
func rates(of device: AudioObjectID) -> [AudioValueRange] { [] }
func isWireless(_ device: AudioObjectID) -> Bool { false }
func setRate(_ wanted: Double, of device: AudioObjectID) async -> Bool { true }
func ask(_ rate: Double, of device: AudioObjectID) {}

enum Permission { case music, sound; func ask() async throws {} }

@MainActor
enum MusicApp {
    static let news = NotificationCenter()
    static let pid: pid_t? = 1
    static func launch() async throws {}
    static func quitHidden() {}
    static func end() async throws -> Bool { true }
    static func knock() -> DispatchSourceTimer { let timer = DispatchSource.makeTimerSource(); timer.resume(); return timer }
}

final class MusicLog {
    enum News {
        case stream(player: String, rate: Double, lossless: Bool)
        case clock(player: String, host: Double, seconds: Double, runs: Bool)
    }
    init?(told: @escaping (News) -> Void) {
        if FakeMusic.wrong.contains("no-log") { return nil }
        music.queue.sync { music.told = told }
    }
    func close() { music.queue.sync { music.told = nil } }
}

final class Tap {
    let rate: UInt32 = 44_100
    let output = AudioObjectID(1)
    init(deliver: @escaping (UnsafePointer<Float>, Int, UInt64) -> Void, queue: DispatchQueue) throws { music.queue.sync { music.tap = (deliver, queue) } }
    func close() { music.queue.sync { music.tap = nil } }
}

struct MusicPlayer {
    func setQueue(_ song: String) { music.set(song, from: 0) }
    func setQueue(_ song: String, from seconds: Double) { music.set(song, from: seconds) }
    func play() { music.play() }
    func pause() { music.pause() }
    func stop() { music.pause() }
    func putNext(_ song: String) -> Bool { music.put(song, "putNext"); return true }
    func putLast(_ song: String) -> Bool { music.put(song, "putLast"); return true }
    func skip() { music.skip() }
    var position: Double {
        get { music.queue.sync { music.place } }
        nonmutating set { music.jump(to: newValue) }
    }
    var state: Int { music.queue.sync { music.plays ? 1 : 2 } }
    var repeatMode: Int { get { 1 } nonmutating set {} }
    var shuffleMode: Int { get { 1 } nonmutating set {} }
}

let music = FakeMusic()

final class FakeMusic: @unchecked Sendable {
    static let wrong = Set((ProcessInfo.processInfo.environment["FAKE_MUSIC"] ?? "").split(separator: ",").map(String.init))
    private static let log = ProcessInfo.processInfo.environment["CADENCE_FAKE_MUSIC_LOG"]
    static let rate = 44_100.0
    static let other = "other"

    let queue = DispatchQueue(label: "fake-music", qos: .userInteractive)
    var tap: ((UnsafePointer<Float>, Int, UInt64) -> Void, DispatchQueue)?
    var told: ((MusicLog.News) -> Void)?
    private(set) var place = 0.0
    private(set) var plays = false
    private var song = "", next: String?
    /// The host second its sound goes on at, once it has loaded or jumped.
    private var due: Double?
    private var planned = false
    private var host = 0.0
    private var timer: DispatchSourceTimer?

    init() {
        let timer = DispatchSource.makeTimerSource(flags: .strict, queue: queue)
        timer.schedule(deadline: .now(), repeating: .milliseconds(10), leeway: .milliseconds(1))
        timer.setEventHandler { [unowned self] in run() }
        self.timer = timer
        host = Double(mach_absolute_time()) / FakeMusic.ticks
        timer.resume()
    }

    private static let ticks: Double = {
        var base = mach_timebase_info_data_t()
        mach_timebase_info(&base)
        return 1e9 * Double(base.denom) / Double(base.numer)
    }()

    private static func length(_ song: String) -> Double { Double(song).map { 30 + ($0 - 1_000_000).truncatingRemainder(dividingBy: 5) + 0.48 } ?? 38 }

    private func note(_ asked: String) {
        guard let path = Self.log, let file = FileHandle(forWritingAtPath: path) else { return }
        file.seekToEndOfFile()
        file.write(Data("{\"at\":\(Int(Date().timeIntervalSince1970 * 1000)),\"asked\":\"\(asked)\"}\n".utf8))
        file.closeFile()
    }
    private func says(_ state: String) {
        let info: [String: Any] = ["Player State": state, "Name": "Made up \(song)", "Artist": "", "Album": "", "Total Time": NSNumber(value: Self.length(song) * 1000)]
        DispatchQueue.main.async { MainActor.assumeIsolated { MusicApp.news.post(name: .init("com.apple.Music.playerInfo"), object: nil, userInfo: info) } }
    }
    private func tells(_ news: MusicLog.News) { if let told { queue.asyncAfter(deadline: .now() + 0.003) { DispatchQueue.main.async { told(news) } } } }

    func set(_ id: String, from seconds: Double) {
        queue.async { [self] in
            note(seconds > 0 ? "set-with-place" : "set")
            halt()
            if seconds > 0, Self.wrong.contains("no-song-with-place") { return }
            (song, next, planned) = (id, nil, false)
            place = Self.wrong.contains("no-place") ? 0 : seconds
            due = host + 1.44
        }
    }
    func play() { queue.async { [self] in note("play"); if !plays, due == nil, !song.isEmpty { due = host + 0.045 } } }
    func pause() { queue.async { [self] in note("pause"); if plays || due != nil { halt(); due = nil; says("Paused") } } }
    func put(_ id: String, _ how: String) {
        queue.async { [self] in
            note(how)
            planned = false
            if how == "putNext", Self.wrong.contains("no-early") { return }
            next = how == "putNext" && Self.wrong.contains("other-next") ? Self.other : id
        }
    }
    func skip() {
        queue.async { [self] in
            note("skip")
            guard let id = next, !Self.wrong.contains("no-skip") else { return }
            halt()
            (song, next, place, planned) = (Self.wrong.contains("skip-elsewhere") ? Self.other : id, nil, 0, false)
            due = host + 0.15
        }
    }
    func jump(to seconds: Double) {
        queue.async { [self] in
            note("jump")
            if plays, Self.wrong.contains("no-jump") { return }
            let went = plays || due != nil
            halt()
            place = seconds
            planned = false
            due = went ? host + 0.08 : nil
        }
    }

    private func halt() {
        if plays { tells(.clock(player: "XX", host: host, seconds: place, runs: false)) }
        plays = false
    }

    private func run() {
        let now = Double(mach_absolute_time()) / Self.ticks
        let count = Int((now - host) * Self.rate)
        guard count > 0 else { return }
        var samples = [Float](repeating: 0, count: count * 2)
        for i in 0..<count {
            let at = host + Double(i) / Self.rate
            if let due, at >= due {
                self.due = nil
                plays = true
                tells(.clock(player: "XX", host: at, seconds: place, runs: true))
                says("Playing")
            }
            if !plays { continue }
            let level = song == Self.other ? 0.02 : place < 0.4 ? 0 : Float(0.05 + 0.9 * place / 40)
            samples[2 * i] = level
            samples[2 * i + 1] = level
            place += 1 / Self.rate
            let left = Self.length(song) - place
            if left < 2.2, !planned, next != nil {
                planned = true
                tells(.clock(player: "XX", host: at + left, seconds: 0, runs: true))
            }
            if left <= 0 {
                if let id = next { (song, next, place, planned) = (id, nil, 0, false); says("Playing") } else { halt(); says("Stopped") }
            }
        }
        let from = host
        host += Double(count) / Self.rate
        if let (deliver, on) = tap { on.async { samples.withUnsafeBufferPointer { deliver($0.baseAddress!, count, UInt64(from * Self.ticks)) } } }
    }
}
#endif
