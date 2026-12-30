import Foundation
import SwiftUI
import UIKit

/// Keadaan + aksi probe tahap 1: membuktikan pairing, tunnel LocalDevVPN,
/// mount DDI, screenshot, tap/swipe/Home, launch app, dan ketik di iOS 17.
@MainActor
final class ProbeModel: ObservableObject {
    @Published var ip = "10.7.0.1"
    @Published var portText = ""
    @Published var pinText = ""
    @Published var typeText = "Halo SkyXi 123"
    @Published var status = "Belum connect"
    @Published var connected = false
    @Published var busy = false
    @Published var countdown: Int?
    @Published var screenshot: UIImage?
    @Published var screenshotMs: Int?
    @Published var services: [String] = []
    @Published var logLines: [String] = []
    @Published var detectedFiles: [DetectedFile] = []

    struct DetectedFile: Identifiable {
        let url: URL
        let size: Int
        var id: String { url.path }
        var name: String { url.lastPathComponent }
    }

    private let bridge = DirectBridge()

    /// Pairing file di Application Support (bukan folder SkyXi yang terlihat
    /// di Files), dikecualikan dari backup, tidak pernah di-log isinya.
    var pairingURL: URL {
        let dir = URL.applicationSupportDirectory
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appending(path: "pairing.plist")
    }

    var pairingExists: Bool {
        FileManager.default.fileExists(atPath: pairingURL.path)
    }

    init() {
        bridge.onNote = { [weak self] text in
            Task { @MainActor in self?.log("rust: \(text)") }
        }
        // Migrasi pairing lama dari Documents (versi 0.1.0) ke Application Support.
        let legacy = URL.documentsDirectory.appending(path: "pairing.plist")
        if !pairingExists, FileManager.default.fileExists(atPath: legacy.path) {
            try? FileManager.default.moveItem(at: legacy, to: pairingURL)
        }
        log("SkyXi probe siap. Nyalakan loopback (LocalDevVPN/Clash Mi) + Developer Mode, HP jangan dikunci.")
        log(pairingExists ? "Pairing file: ada" : "Pairing file: belum ada (deteksi file di folder SkyXi atau pairing dari HP ini)")
        detectFiles()
    }

    func log(_ text: String) {
        let time = DateFormatter.localizedString(from: Date(), dateStyle: .none, timeStyle: .medium)
        logLines.append("[\(time)] \(text)")
    }

    var logText: String { logLines.joined(separator: "\n") }

    func copyLog() {
        UIPasteboard.general.string = logText
        log("Log disalin ke clipboard")
    }

    // MARK: - Pairing

    /// Cara Code2Video: pairing file dipindah ke Files > On My iPhone > SkyXi,
    /// app mendeteksinya sendiri. File picker iOS tidak bisa diandalkan di HP xel
    /// (file tampil tapi tidak bisa dipilih), jadi deteksi folder jalur utamanya.
    func detectFiles() {
        let fm = FileManager.default
        let docs = URL.documentsDirectory
        let urls = (try? fm.contentsOfDirectory(
            at: docs,
            includingPropertiesForKeys: [.isRegularFileKey, .fileSizeKey, .contentModificationDateKey],
            options: [.skipsHiddenFiles]
        )) ?? []
        detectedFiles = urls.compactMap { url in
            guard url.lastPathComponent != "pairing.plist",
                  let values = try? url.resourceValues(forKeys: [.isRegularFileKey, .fileSizeKey]),
                  values.isRegularFile == true
            else { return nil }
            return DetectedFile(url: url, size: values.fileSize ?? 0)
        }
        .sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
        log("Deteksi folder SkyXi: \(detectedFiles.count) file\(detectedFiles.isEmpty ? " (pindahkan pairing file ke Files > On My iPhone > SkyXi, lalu deteksi lagi)" : ": " + detectedFiles.map(\.name).joined(separator: ", "))")
    }

    func useDetected(_ file: DetectedFile) {
        importPairing(from: file.url)
    }

    func importPairing(from url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        do {
            let data = try Data(contentsOf: url)
            try savePairing(data)
            log("Pairing file diimpor (\(data.count) byte)")
            status = "Pairing file siap, tinggal Connect"
        } catch {
            log("Impor pairing gagal: \(error.localizedDescription)")
        }
    }

    func pairHere() {
        run("Pairing dari HP ini") {
            let port = await self.resolvePort()
            self.log("Pair-setup ke \(self.ip):\(port) — kalau HP menampilkan Trust/PIN, jawab sekarang")
            try await DirectBridge.pairHere(
                host: self.ip,
                port: port,
                outPath: self.pairingURL.path,
                pin: self.pinText.isEmpty ? nil : self.pinText
            )
            self.excludeFromBackup(self.pairingURL)
            self.log("Pairing dari HP BERHASIL, file tersimpan")
            self.status = "Pairing berhasil, tinggal Connect"
        }
    }

    private func savePairing(_ data: Data) throws {
        try data.write(to: pairingURL, options: [.atomic, .completeFileProtection])
        excludeFromBackup(pairingURL)
    }

    private func excludeFromBackup(_ url: URL) {
        var url = url
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? url.setResourceValues(values)
    }

    // MARK: - Connect

    /// Port dari field bila diisi, selain itu cari Bonjour lo0, fallback 49152.
    private func resolvePort() async -> UInt16 {
        if let manual = UInt16(portText), manual != 0 {
            log("Port pairing manual: \(manual)")
            return manual
        }
        if let found = await PairingPort.find() {
            log("Port pairing dari Bonjour: \(found)")
            return found
        }
        log("Port pairing tidak ketemu via Bonjour, fallback 49152")
        return 49152
    }

    func connect() {
        run("Connect") {
            guard self.pairingExists else {
                throw DirectBridge.Failure(code: -1, message: "pairing file belum ada")
            }
            var diskDir = DiskImage.downloaded
            if diskDir == nil {
                self.log("Developer disk image belum ada, download ~19,5 MB dulu (internet wajib)")
                diskDir = try await DiskImage.download()
                self.log("Disk image terunduh + hash cocok")
            } else {
                self.log("Disk image sudah ada di cache")
            }
            let port = await self.resolvePort()
            self.log("Connect ke \(self.ip):\(port) (mount DDI bisa sampai ~1 menit)")
            try await self.bridge.connect(
                host: self.ip,
                port: port,
                pairingPath: self.pairingURL.path,
                diskImageDir: diskDir?.path
            )
            self.connected = true
            self.status = "Connect BERHASIL"
            self.log("Connect BERHASIL")
            self.services = try await self.bridge.services()
            self.log("Layanan RSD (\(self.services.count)): \(self.services.joined(separator: ", "))")
        }
    }

    func cancel() {
        bridge.cancel()
        log("Dibatalkan user")
    }

    func disconnect() {
        bridge.close()
        connected = false
        status = "Putus"
        log("Koneksi ditutup")
    }

    // MARK: - Aksi probe

    func takeScreenshot() {
        run("Screenshot") {
            let (data, ms) = try await self.bridge.screenshot()
            self.screenshot = UIImage(data: data)
            self.screenshotMs = ms
            self.log("Screenshot \(data.count) byte dalam \(ms) ms")
        }
    }

    func tapCenter() {
        run("Tap tengah") {
            try await self.countDown()
            try await self.bridge.tapCenter()
            self.log("Tap tengah terkirim")
        }
    }

    func swipeUp() {
        run("Swipe up") {
            try await self.bridge.swipeUp()
            self.log("Swipe up terkirim")
        }
    }

    func home() {
        run("Home") {
            try await self.bridge.home()
            self.log("Tombol Home terkirim")
        }
    }

    func openCalculator() {
        run("Buka Kalkulator") {
            try await self.bridge.launch(bundleId: "com.apple.calculator")
            self.log("Kalkulator dibuka lewat appservice")
        }
    }

    func typeTestText() {
        run("Ketik teks uji") {
            try await self.countDown()
            try await self.bridge.type(self.typeText)
            self.log("Teks terkirim: \(self.typeText)")
        }
    }

    private func countDown() async throws {
        for n in [3, 2, 1] {
            countdown = n
            log("Hitung mundur \(n)… pindah ke app tujuan sekarang")
            try await Task.sleep(for: .seconds(1))
        }
        countdown = nil
    }

    // MARK: - Pembantu

    private func run(_ name: String, _ work: @escaping () async throws -> Void) {
        guard !busy else { return }
        busy = true
        Task {
            do {
                try await work()
            } catch {
                log("\(name) GAGAL: \(error.localizedDescription)")
                if name == "Connect" {
                    connected = false
                    status = "Connect gagal, lihat log"
                }
            }
            countdown = nil
            busy = false
        }
    }
}
