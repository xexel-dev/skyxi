# SkyXi

Kontrol iPhone pakai suara untuk iOS 17: kamu ngomong, SkyXi lihat layar,
lalu tap/swipe/ketik/buka app sendiri. Otaknya Gemini (API key gratis
punyamu, dimasukkan di app — tahap berikutnya).

Repo ini sekarang berisi **probe tahap 1**: app kecil untuk membuktikan jalur
kontrolnya jalan di iPhone 12 iOS 17.5.1 sebelum agent suaranya dibangun.
Belum ada Gemini/voice di build ini.

## Cara kerja

App sideload tidak bisa melihat/menyentuh app lain. SkyXi memakai layanan
developer iPhone itu sendiri (yang biasa dipakai Xcode dari Mac), dicapai dari
HP sendiri lewat tunnel lokal:

- **Loopback eksternal** sebagai tunnel lokal `10.7.0.1` — LocalDevVPN bila
  sudah terinstall (sudah dicabut dari App Store Desember 2026, jangan
  dihapus), atau Clash Mi gratis + profil Loopback
  (`https://iamgasgass.github.io/iLoaderX/Loopback.yaml`). Menggantikan
  Network Extension bawaan yang butuh team berbayar. WireGuard sendirian
  tidak bisa: SkyXi belum menjawab sebagai peer tunnel-nya.
- **RemotePairing file** sebagai kunci pairing. Ini file RemotePairing,
  **bukan** lockdown pairing file SideStore/StikDebug; tidak bisa saling ganti.
  Isinya kunci kontrol penuh HP: jangan dibagikan, jangan di-log.
- **Developer disk image** (~19,5 MB) diunduh app sekali, dimuat sendiri bila
  HP belum punya (Apple menandatangani tiap muatan, internet wajib saat itu).
  Image hilang tiap restart HP dan dimuat ulang dari cache.
- Tap/swipe/ketik/Home lewat layanan HID, screenshot PNG lewat layanan
  screencapture, buka app lewat appservice. Stream video sengaja tidak dipakai
  (mematikan mikrofon semua app).

Transport diadaptasi dari [droidrun/ios-autopilot](https://github.com/droidrun/ios-autopilot)
(MIT) di atas [idevice](https://github.com/jkcoxson/idevice) (MIT); lihat
`NOTICE` dan `LICENSE`.

## Setup di HP

1. Siapkan loopback: LocalDevVPN bila sudah ada, atau Clash Mi + profil Loopback.
2. Nyalakan **Developer Mode**: Settings → Privacy & Security → Developer Mode
   (muncul setelah app sideload pertama terpasang), lalu restart bila diminta.
3. Install `SkyXi-unsigned.ipa` lewat AltStore/SideStore.
4. Nyalakan loopback-nya, Wi-Fi on, HP jangan dikunci.

## Urutan tes probe

1. **Pairing dari HP ini** — uji paling rawan duluan. Tekan tombolnya; kalau HP
   menampilkan Trust/PIN, jawab. Sukses = pairing file tersimpan. Gagal =
   catat log-nya; fallback-nya pairing file dibuat di komputer, dipindah ke
   **Files > On My iPhone > SkyXi**, lalu tombol **Deteksi file di folder
   SkyXi** dan pencet nama file-nya (cara Code2Video, tanpa file picker).
2. **Connect** — pertama kali download DDI + mount bisa ~1 menit. Log harus
   menampilkan daftar layanan RSD sebelum/sesudah mount, dan layanan
   `com.apple.coredevice.hid.indigo` harus ada sesudahnya.
3. **Screenshot** — PNG tampil + waktu ms. Ulangi beberapa kali, catat ms-nya.
4. **Tap tengah** — hitung mundur 3 detik, pindah ke app lain (mis. Kalkulator),
   tap harus mengenai tengah layar app itu.
5. **Swipe up**, **Home**, **Buka Kalkulator** — konfirmasi visual tiap aksi.
6. **Ketik teks uji** — buka Notes, fokus kolom teks saat hitung mundur,
   teks harus terketik.
7. Restart HP, Connect lagi — DDI harus termuat ulang dari cache tanpa download.
8. Apa pun hasilnya: tekan **Salin log** dan kirim log-nya.

## Build

IPA unsigned dibangun CI (tidak ada Xcode di mesin lokal):

- Utama: Codemagic (`codemagic.yaml`, Mac mini M2) — resep yang sama dengan
  Code2Video: Rust staticlib `aarch64-apple-ios`, XcodeGen, `SYMROOT`,
  assert `MinimumOSVersion` 17.0 + arm64 + tanpa dylib Rust.
- Cadangan: GitHub Actions (`.github/workflows/build-ipa.yml`, macos-15).

Struktur: `SkyXi/` app SwiftUI probe, `rust/` crate `skyxi-direct`
(staticlib+rlib, FFI `sx_*` di `rust/include/skyxi_direct.h`),
`project.yml` XcodeGen (deployment target 17.0, bundle `com.xel.skyxi`).
