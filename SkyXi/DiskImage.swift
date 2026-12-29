// Diadaptasi dari App/Skydive/DiskImage.swift milik droidrun/ios-autopilot
// (MIT, Copyright (c) 2025 Niels Schmidt); jalur cryptex (iOS 26.4+) dibuang,
// probe iOS 17 hanya image personalized. Lihat NOTICE.
import CryptoKit
import Foundation

/// Developer disk image, tempat layanan kontrol HP tinggal. App mengunduhnya
/// sekali (~19,5 MB) dan library Rust memuatnya bila belum ada (rust/src/ddi.rs).
/// File-nya salinan image Xcode yang juga dipakai tool lain, dipin ke satu versi
/// dan dicek hash-nya.
enum DiskImage {
    struct Failure: LocalizedError {
        let errorDescription: String?
    }

    private struct File {
        let name: String
        let size: Int
        let sha256: String
    }

    private static let version = "76b9671e92e25ee2edd461ddf2e16de42b5fde5a"
    private static let source = "https://raw.githubusercontent.com/doronz88/DeveloperDiskImage/\(version)/PersonalizedImages/"

    private static let kind = "Xcode_iOS_DDI_Personalized"

    private static let files: [File] = [
        File(name: "BuildManifest.plist", size: 800656, sha256: "9fee1f773fae2c81f313d4e04872a756d4cce2896354d6321e6d66fbb9b91816"),
        File(name: "Image.dmg", size: 19532800, sha256: "90e3ceb3dfb331f1336a8825a033057ca9472ed7a327bb9aedf86caf734bc51e"),
        File(name: "Image.dmg.trustcache", size: 1983, sha256: "9a37d231c13a26745a40d5f786c57dc6b7ea9de4243fd196aba02cbd576370f5"),
    ]

    private static let root = URL.applicationSupportDirectory.appending(path: "DiskImage", directoryHint: .isDirectory)
    private static var folder: URL { root.appending(path: "\(kind)-\(version.prefix(7))", directoryHint: .isDirectory) }

    /// Folder image-nya, bila sudah terunduh.
    static var downloaded: URL? {
        let dir = folder
        return files.allSatisfy { size(dir.appending(path: $0.name)) == $0.size } ? dir : nil
    }

    private static func size(_ file: URL) -> Int? {
        try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize
    }

    /// Mengunduh image (atau yang kurang) dan mengembalikan foldernya. File hanya
    /// disimpan setelah hash-nya cocok.
    static func download() async throws -> URL {
        let dir = folder
        let fm = FileManager.default
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        // Image versi lain tidak dipakai lagi.
        for old in (try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? [] where old.lastPathComponent != dir.lastPathComponent {
            try? fm.removeItem(at: old)
        }
        for file in files {
            let target = dir.appending(path: file.name)
            if size(target) == file.size { continue }
            guard let url = URL(string: source + kind + "/" + file.name) else { continue }
            let (temp, response) = try await URLSession.shared.download(from: url)
            defer { try? fm.removeItem(at: temp) }
            guard (response as? HTTPURLResponse)?.statusCode == 200 else {
                throw Failure(errorDescription: "developer disk image gagal diunduh (HTTP bukan 200)")
            }
            let hash = SHA256.hash(data: try Data(contentsOf: temp, options: .mappedIfSafe)).map { String(format: "%02x", $0) }.joined()
            guard hash == file.sha256 else {
                throw Failure(errorDescription: "developer disk image hasil unduhan hash-nya tidak cocok")
            }
            try? fm.removeItem(at: target)
            try fm.moveItem(at: temp, to: target)
        }
        var excluded = root
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? excluded.setResourceValues(values)
        return dir
    }
}
