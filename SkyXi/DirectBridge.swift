import Foundation

/// Jembatan Swift ke library Rust skyxi-direct (FFI sx_* di skyxi_direct.h).
/// Semua panggilan FFI blokir, jadi dijalankan di queue serial latar; pola ini
/// mengikuti DirectControl.swift milik Autopilot (MIT, lihat NOTICE).
final class DirectBridge {
    struct Failure: LocalizedError {
        let code: Int32
        let message: String
        var errorDescription: String? {
            code == -2 ? "\(message) (sebagian mungkin sudah terkirim, jangan ulangi buta)" : message
        }
    }

    private final class NoteBox {
        var onNote: ((String) -> Void)?
    }

    private let queue = DispatchQueue(label: "skyxi.bridge", qos: .userInitiated)
    private let noteBox = NoteBox()
    private var session: OpaquePointer?

    var onNote: ((String) -> Void)? {
        get { noteBox.onNote }
        set { noteBox.onNote = newValue }
    }

    deinit { close() }

    /// Membatalkan panggilan yang sedang menunggu (mis. connect/mount DDI).
    func cancel() {
        if let session { sx_cancel(session) }
    }

    func close() {
        if let session {
            sx_close(session)
            self.session = nil
        }
    }

    /// Membuka sesi dan menyambung (termasuk mount DDI bila perlu).
    func connect(host: String, port: UInt16, pairingPath: String, diskImageDir: String?) async throws {
        close()
        let ctx = Unmanaged.passUnretained(noteBox).toOpaque()
        guard let opened = host.withCString({ hostPtr in
            pairingPath.withCString { pairingPtr in
                withOptionalCString(diskImageDir) { diskPtr in
                    sx_open(hostPtr, port, pairingPtr, diskPtr, ctx) { ctx, text in
                        guard let ctx, let text else { return }
                        Unmanaged<NoteBox>.fromOpaque(ctx).takeUnretainedValue().onNote?(String(cString: text))
                    }
                }
            }
        }) else {
            throw Failure(code: -1, message: "sx_open gagal (host/path tidak valid?)")
        }
        session = opened
        try await call { s, err, n in sx_connect(s, err, n) }
    }

    func services() async throws -> [String] {
        let text: String = try await withSession { s in
            var err = [CChar](repeating: 0, count: 1024)
            var buf = [CChar](repeating: 0, count: 16384)
            let needed = sx_services(s, &buf, buf.count, &err, err.count)
            if needed < 0 { throw Failure(code: needed, message: String(cString: err)) }
            return String(cString: buf)
        }
        return text.split(separator: "\n").map(String.init)
    }

    /// Screenshot PNG + waktu tempuh ms.
    func screenshot() async throws -> (data: Data, ms: Int) {
        try await withSession { s in
            var err = [CChar](repeating: 0, count: 1024)
            var out: UnsafeMutablePointer<UInt8>?
            var outLen = 0
            let start = Date()
            let code = sx_screenshot(s, &out, &outLen, &err, err.count)
            let ms = Int(Date().timeIntervalSince(start) * 1000)
            if code != 0 { throw Failure(code: code, message: String(cString: err)) }
            guard let out, outLen > 0 else { throw Failure(code: -1, message: "screenshot kosong") }
            defer { sx_free_bytes(out, outLen) }
            return (Data(bytes: out, count: outLen), ms)
        }
    }

    /// Usapan jari; titik sebagai fraksi layar 0-1 + waktu ms.
    func stroke(_ points: [(x: Double, y: Double, atMs: UInt32)]) async throws {
        let pts = points.map {
            SxPoint(x: UInt16(max(0, min(1, $0.x)) * 65535), y: UInt16(max(0, min(1, $0.y)) * 65535), at_ms: $0.atMs)
        }
        try await call { s, err, n in
            pts.withUnsafeBufferPointer { sx_stroke(s, $0.baseAddress, $0.count, err, n) }
        }
    }

    func tapCenter() async throws {
        try await stroke([(0.5, 0.5, 0), (0.5, 0.5, 80)])
    }

    func swipeUp() async throws {
        try await stroke([(0.5, 0.8, 0), (0.5, 0.3, 250)])
    }

    func home() async throws {
        try await call { s, err, n in sx_button(s, HidKeys.buttonPage, HidKeys.homeButton, 1, err, n) }
    }

    func launch(bundleId: String) async throws {
        try await call { s, err, n in bundleId.withCString { sx_launch(s, $0, err, n) } }
    }

    func copy(_ text: String) async throws {
        try await call { s, err, n in text.withCString { sx_copy(s, $0, err, n) } }
    }

    func key(_ usage: UInt16, down: Bool) async throws {
        try await call { s, err, n in sx_key(s, usage, down, err, n) }
    }

    /// Mengetik teks: tombol HID untuk karakter US, sisanya lewat clipboard + Cmd+V.
    func type(_ text: String) async throws {
        if let strokes = HidKeys.strokes(text) {
            for stroke in strokes {
                var held: [UInt16] = []
                if stroke.option { held.append(HidKeys.leftAlt) }
                if stroke.shift { held.append(HidKeys.leftShift) }
                for usage in held { try await key(usage, down: true) }
                try await key(stroke.usage, down: true)
                try await key(stroke.usage, down: false)
                for usage in held.reversed() { try await key(usage, down: false) }
            }
        } else {
            try await copy(text)
            try await key(HidKeys.leftCmd, down: true)
            let v = HidKeys.strokes("v")![0].usage
            try await key(v, down: true)
            try await key(v, down: false)
            try await key(HidKeys.leftCmd, down: false)
        }
    }

    /// Uji pair-setup dari HP ini sendiri lewat tunnel lokal.
    static func pairHere(host: String, port: UInt16, outPath: String, pin: String?) async throws {
        try await withCheckedThrowingContinuation { (c: CheckedContinuation<Void, Error>) in
            DispatchQueue.global(qos: .userInitiated).async {
                var err = [CChar](repeating: 0, count: 1024)
                let code = host.withCString { hostPtr in
                    outPath.withCString { outPtr in
                        withOptionalCString(pin) { pinPtr in
                            sx_pair_here(hostPtr, port, outPtr, pinPtr, &err, err.count)
                        }
                    }
                }
                if code == 0 {
                    c.resume()
                } else {
                    c.resume(throwing: Failure(code: code, message: String(cString: err)))
                }
            }
        }
    }

    // MARK: - Internal

    private func withSession<T>(_ body: @escaping (OpaquePointer) throws -> T) async throws -> T {
        guard let session else { throw Failure(code: -1, message: "belum connect") }
        return try await withCheckedThrowingContinuation { c in
            queue.async {
                do { c.resume(returning: try body(session)) } catch { c.resume(throwing: error) }
            }
        }
    }

    private func call(_ body: @escaping (OpaquePointer, UnsafeMutablePointer<CChar>, Int) -> Int32) async throws {
        try await withSession { s in
            var err = [CChar](repeating: 0, count: 1024)
            let code = body(s, &err, err.count)
            if code != 0 { throw Failure(code: code, message: String(cString: err)) }
        }
    }
}

private func withOptionalCString<T>(_ string: String?, _ body: (UnsafePointer<CChar>?) -> T) -> T {
    if let string {
        return string.withCString { body($0) }
    }
    return body(nil)
}
