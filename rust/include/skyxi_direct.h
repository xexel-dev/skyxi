// Antarmuka C library Rust skyxi-direct (rust/src/lib.rs).
// Diadaptasi dari Direct/include/skydive_direct.h milik droidrun/ios-autopilot
// (MIT, Copyright (c) 2025 Niels Schmidt); lihat NOTICE di root repo.
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct SxSession SxSession;
typedef struct { uint16_t x; uint16_t y; uint32_t at_ms; } SxPoint;
typedef void (*SxNoteCallback)(void *ctx, const char *text);

/// `port`: port layanan pairing (dari Bonjour), atau 0 untuk port biasa 49152.
/// `disk_image`: folder developer disk image hasil download, dimuat bila HP belum
/// punya, atau NULL. Belum ada koneksi sampai panggilan pertama.
SxSession *sx_open(const char *host, uint16_t port, const char *pairing_path, const char *disk_image, void *ctx,
                   SxNoteCallback on_note);
// Panggilan di bawah mengembalikan 0, atau -1 dengan alasan di `err`, atau -2 bila
// sebagian permintaan mungkin sudah sampai ke HP (mis. timeout): mengirim ulang
// bisa menggandakan bagian itu.
int32_t sx_connect(SxSession *s, char *err, size_t err_len);
/// Daftar layanan RSD (satu nama per baris) ke `buf`; mengembalikan jumlah byte
/// yang dibutuhkan (tanpa NUL), atau -1/-2 seperti di atas.
int32_t sx_services(SxSession *s, char *buf, size_t buf_len, char *err, size_t err_len);
/// Screenshot PNG; `*out` dibebaskan dengan sx_free_bytes.
int32_t sx_screenshot(SxSession *s, uint8_t **out, size_t *out_len, char *err, size_t err_len);
void sx_free_bytes(uint8_t *p, size_t len);
/// Satu usapan jari: turun di titik pertama, lewat titik lain sesuai waktunya, terangkat di titik terakhir.
/// Koordinat 0-65535 relatif layar. Tap = dua titik sama berjarak waktu singkat.
int32_t sx_stroke(SxSession *s, const SxPoint *points, size_t count, char *err, size_t err_len);
/// Satu sampel jari: turun/bergerak bila `touching`, selain itu terangkat.
int32_t sx_touch(SxSession *s, bool touching, uint16_t x, uint16_t y, char *err, size_t err_len);
/// Tombol keyboard (usage HID keyboard page) turun/naik.
int32_t sx_key(SxSession *s, uint16_t usage, bool down, char *err, size_t err_len);
// Ditekan lalu dilepas, `times` kali berurutan. Home = page 0x0C, usage 0x40.
int32_t sx_button(SxSession *s, uint16_t page, uint16_t usage, uint32_t times, char *err, size_t err_len);
/// Menaruh teks UTF-8 ke clipboard HP menggantikan isinya.
int32_t sx_copy(SxSession *s, const char *text, char *err, size_t err_len);
/// Membuka app berdasarkan bundle id, mis. "com.apple.calculator".
int32_t sx_launch(SxSession *s, const char *bundle_id, char *err, size_t err_len);
/// Uji pair-setup dari HP ini sendiri lewat tunnel lokal: membuat pairing file baru
/// di `out_path`. `pin` boleh NULL (dicoba "000000"). Blokir sampai selesai/gagal;
/// jangan panggil di main thread.
int32_t sx_pair_here(const char *host, uint16_t port, const char *out_path, const char *pin, char *err,
                     size_t err_len);
/// Mengakhiri koneksi sekarang, dari thread mana pun: panggilan yang menunggu langsung gagal.
/// Tutup sesi sesudahnya.
void sx_cancel(const SxSession *s);
void sx_close(SxSession *s);
