//! Mengendalikan iPhone ini lewat layanan developer-nya sendiri, dicapai lewat
//! tunnel lokal (LocalDevVPN) dengan RemotePairing file: tap, ketik, tombol,
//! screenshot, buka app — satu koneksi dipertahankan selama sesi.
//!
//! Diadaptasi dari Direct/src/lib.rs milik droidrun/ios-autopilot
//! (MIT, Copyright (c) 2025 Niels Schmidt). Perubahan probe SkyXi: prefix FFI
//! sx_, job services/screenshot/launch, pair_here, tanpa drag/lift dan tanpa
//! pairing iOS 27 (pair.rs Autopilot).

pub mod ddi;
pub mod link;
pub mod pairing;

use link::Link;
use std::ffi::{CStr, CString, c_char, c_void};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

pub use link::RP_HOST;

const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const RETRY_MAX: Duration = Duration::from_secs(10);

pub type NoteCallback = unsafe extern "C" fn(ctx: *mut c_void, text: *const c_char);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SxPoint {
    pub x: u16,
    pub y: u16,
    pub at_ms: u32,
}

enum Job {
    Connect,
    Services,
    Screenshot,
    Touch { touching: bool, x: u16, y: u16 },
    Stroke(Vec<(u16, u16, u32)>),
    Key { usage: u16, down: bool },
    Button { page: u16, usage: u16, times: u32 },
    Copy(String),
    Launch(String),
}

enum Output {
    Unit,
    Text(String),
    Bytes(Vec<u8>),
}

/// Kenapa permintaan gagal, dan apakah sebagian mungkin sudah sampai ke HP:
/// mengirim ulang bisa menggandakan bagian itu.
struct Failed {
    why: String,
    partly: bool,
}

impl<T: Into<String>> From<T> for Failed {
    fn from(why: T) -> Self {
        Self { why: why.into(), partly: false }
    }
}

type Reply = oneshot::Sender<Result<Output, Failed>>;

struct Request {
    job: Job,
    reply: Reply,
}

pub struct SxSession {
    rt: tokio::runtime::Runtime,
    tx: Option<mpsc::UnboundedSender<Request>>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// Di-set untuk mengakhiri worker, dan apa pun yang sedang ditunggunya.
    stop: watch::Sender<bool>,
}

/// Pointer dari app untuk callback-nya; app menjaganya hidup sampai sx_close kembali.
#[derive(Clone, Copy)]
struct Context(*mut c_void);
unsafe impl Send for Context {}
unsafe impl Sync for Context {}

type Note = Arc<dyn Fn(&str) + Send + Sync>;

impl SxSession {
    fn call(&self, job: Job) -> Result<Output, Failed> {
        let tx = self.tx.as_ref().ok_or("closed")?;
        // Connect bisa memuat disk image, lebih lama dari permintaan lain.
        let limit = if matches!(job, Job::Connect) {
            link::OPEN_TIMEOUT * 2 + ddi::LOAD_TIMEOUT + Duration::from_secs(5)
        } else {
            CALL_TIMEOUT
        };
        let (reply, answer) = oneshot::channel();
        tx.send(Request { job, reply }).map_err(|_| "closed")?;
        self.rt.block_on(async {
            match tokio::time::timeout(limit, answer).await {
                Ok(Ok(result)) => result,
                Ok(Err(_)) => Err("closed".into()),
                // Seberapa jauh jalannya tidak diketahui. Membuang `answer`
                // memberi tahu worker untuk menyerah.
                Err(_) => Err(Failed { why: "timeout".into(), partly: true }),
            }
        })
    }

    fn call_unit(&self, job: Job) -> Result<(), Failed> {
        self.call(job).map(|_| ())
    }
}

/// Melayani permintaan berurutan lewat satu link, dan membuka ulang link bila putus.
async fn serve(
    host: IpAddr,
    port: u16,
    rp_path: String,
    disk_image: Option<PathBuf>,
    note: Note,
    mut rx: mpsc::UnboundedReceiver<Request>,
) {
    let mut link: Option<Link> = None;
    let mut retry: Option<(Instant, Duration)> = None;
    loop {
        let dead = link.as_ref().map(|l| l.dead.clone());
        let request = tokio::select! {
            r = rx.recv() => match r { Some(r) => r, None => break },
            _ = async { match &dead { Some(d) => d.notify.notified().await, None => std::future::pending().await } } => {
                note("koneksi ke layanan HP putus; menyambung ulang");
                link = None;
                retry = Some((Instant::now(), Duration::from_secs(1)));
                continue;
            }
            _ = async { match retry { Some((at, _)) => tokio::time::sleep_until(at).await, None => std::future::pending().await } } => {
                let wait = retry.map_or(Duration::from_secs(1), |(_, w)| w);
                match Link::open(host, port, &rp_path, disk_image.as_deref(), &*note).await {
                    Ok(l) => { note("tersambung lagi"); link = Some(l); retry = None; }
                    Err(e) => { note(&format!("sambung ulang gagal: {e}")); retry = Some((Instant::now() + wait, (wait * 2).min(RETRY_MAX))); }
                }
                continue;
            }
        };
        let Request { job, mut reply } = request;
        // Pemanggil berhenti menunggu: yang dimintanya tidak boleh jalan belakangan.
        if reply.is_closed() {
            continue;
        }
        if link.as_ref().is_some_and(|l| l.dead.is_set()) {
            link = None;
        }
        if link.is_none() {
            match Link::open(host, port, &rp_path, disk_image.as_deref(), &*note).await {
                Ok(l) => {
                    link = Some(l);
                    retry = None;
                }
                Err(e) => {
                    let _ = reply.send(Err(e.into()));
                    continue;
                }
            }
        }
        let Some(l) = link.as_mut() else { continue };
        let before = l.sent;
        let work = async {
            match job {
                Job::Connect => Ok(Output::Unit),
                Job::Services => Ok(Output::Text(l.services().join("\n"))),
                Job::Screenshot => l.screenshot().await.map(Output::Bytes),
                Job::Touch { touching, x, y } => l.touch(touching, x, y).await.map(|_| Output::Unit),
                Job::Stroke(points) => l.stroke(&points).await.map(|_| Output::Unit),
                Job::Key { usage, down } => l.key(usage, down).await.map(|_| Output::Unit),
                Job::Button { page, usage, times } => l.button(page, usage, times).await.map(|_| Output::Unit),
                Job::Copy(text) => l.copy(&text).await.map(|_| Output::Unit),
                Job::Launch(bundle_id) => l.launch(&bundle_id).await.map(|_| Output::Unit),
            }
        };
        let result = tokio::select! {
            r = work => Some(r),
            _ = reply.closed() => None,
        };
        let Some(result) = result else {
            // Ditinggal di tengah: sisanya tidak boleh jalan, link tidak diketahui keadaannya.
            link = None;
            continue;
        };
        let partly = l.sent != before;
        let _ = reply.send(result.map_err(|why| Failed { why, partly }));
    }
}

unsafe fn cstr<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() { None } else { unsafe { CStr::from_ptr(p) }.to_str().ok() }
}

/// 0, atau alasan di `err` dengan -1, atau -2 bila sebagian permintaan mungkin
/// sudah sampai ke HP.
unsafe fn report<T>(result: Result<T, Failed>, err: *mut c_char, err_len: usize) -> i32 {
    match result {
        Ok(_) => 0,
        Err(Failed { why: text, partly }) => {
            if !err.is_null() && err_len > 0 {
                let n = text.len().min(err_len - 1);
                unsafe {
                    std::ptr::copy_nonoverlapping(text.as_ptr(), err as *mut u8, n);
                    *err.add(n) = 0;
                }
            }
            if partly { -2 } else { -1 }
        }
    }
}

/// Memulai sesi ke layanan di `host`; belum ada koneksi sampai panggilan pertama.
/// Null bila argumen buruk.
///
/// `port` port layanan pairing, atau 0 untuk port biasa. `disk_image` folder
/// developer disk image hasil download, dimuat bila HP belum punya; boleh null.
///
/// # Safety
/// `host` dan `pairing_path` NUL-terminated, `disk_image` juga kecuali null.
/// `ctx` tetap valid sampai sx_close kembali; callback dipanggil di thread latar.
/// Semua panggilan blokir: jangan panggil di main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_open(
    host: *const c_char,
    port: u16,
    pairing_path: *const c_char,
    disk_image: *const c_char,
    ctx: *mut c_void,
    on_note: Option<NoteCallback>,
) -> *mut SxSession {
    let (Some(host), Some(path)) = (unsafe { cstr(host) }, unsafe { cstr(pairing_path) }) else {
        return std::ptr::null_mut();
    };
    let Ok(host) = host.parse::<IpAddr>() else { return std::ptr::null_mut() };
    let port = if port == 0 { link::RP_PORT } else { port };
    let Ok(rt) = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() else {
        return std::ptr::null_mut();
    };
    let ctx = Context(ctx);
    let note: Note = Arc::new(move |text: &str| {
        if let (Some(cb), Ok(text)) = (on_note, CString::new(text)) {
            let ctx = ctx;
            unsafe { cb(ctx.0, text.as_ptr()) }
        }
    });
    let (tx, rx) = mpsc::unbounded_channel();
    let (stop, mut stopped) = watch::channel(false);
    // Future layanan idevice tidak Send, jadi link hidup di thread-nya sendiri.
    let handle = rt.handle().clone();
    let path = path.to_string();
    let disk_image = unsafe { cstr(disk_image) }.map(PathBuf::from);
    let Ok(worker) = std::thread::Builder::new().name("skyxi-direct".into()).spawn(move || {
        handle.block_on(async {
            tokio::select! {
                _ = serve(host, port, path, disk_image, note, rx) => {}
                _ = stopped.wait_for(|s| *s) => {}
            }
        })
    }) else {
        return std::ptr::null_mut();
    };
    Box::into_raw(Box::new(SxSession { rt, tx: Some(tx), worker: Some(worker), stop }))
}

/// Menyambung sekarang (termasuk mount DDI bila perlu). 0 sukses, -1 alasan di `err`.
///
/// # Safety
/// `s` dari sx_open; `err` menunjuk `err_len` byte bisa-tulis atau null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_connect(s: *mut SxSession, err: *mut c_char, err_len: usize) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    unsafe { report(s.call_unit(Job::Connect), err, err_len) }
}

/// Daftar layanan RSD, satu nama per baris, ke `buf` (selalu NUL-terminated bila
/// muat). Mengembalikan jumlah byte yang dibutuhkan tanpa NUL, atau -1/-2.
///
/// # Safety
/// Seperti sx_connect; `buf` menunjuk `buf_len` byte bisa-tulis atau null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_services(
    s: *mut SxSession,
    buf: *mut c_char,
    buf_len: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    match s.call(Job::Services) {
        Ok(Output::Text(text)) => {
            if !buf.is_null() && buf_len > 0 {
                let n = text.len().min(buf_len - 1);
                unsafe {
                    std::ptr::copy_nonoverlapping(text.as_ptr(), buf as *mut u8, n);
                    *buf.add(n) = 0;
                }
            }
            text.len().min(i32::MAX as usize) as i32
        }
        Ok(_) => -1,
        Err(f) => unsafe { report::<()>(Err(f), err, err_len) },
    }
}

/// Screenshot PNG ke `*out`/`*out_len`; bebaskan dengan sx_free_bytes.
///
/// # Safety
/// Seperti sx_connect; `out` dan `out_len` bisa-tulis.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_screenshot(
    s: *mut SxSession,
    out: *mut *mut u8,
    out_len: *mut usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    if out.is_null() || out_len.is_null() {
        return -1;
    }
    match s.call(Job::Screenshot) {
        Ok(Output::Bytes(bytes)) => {
            let mut boxed = bytes.into_boxed_slice();
            let (ptr, len) = (boxed.as_mut_ptr(), boxed.len());
            std::mem::forget(boxed);
            unsafe {
                *out = ptr;
                *out_len = len;
            }
            0
        }
        Ok(_) => -1,
        Err(f) => unsafe { report::<()>(Err(f), err, err_len) },
    }
}

/// Membebaskan byte dari sx_screenshot.
///
/// # Safety
/// `p`/`len` persis dari sx_screenshot, dibebaskan sekali.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_free_bytes(p: *mut u8, len: usize) {
    if !p.is_null() {
        drop(unsafe { Box::from_raw(std::slice::from_raw_parts_mut(p, len)) });
    }
}

/// Satu usapan jari: turun di titik pertama, lewat titik lain sesuai waktunya,
/// terangkat di titik terakhir.
///
/// # Safety
/// Seperti sx_connect; `points` berisi `count` titik.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_stroke(
    s: *mut SxSession,
    points: *const SxPoint,
    count: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    if points.is_null() || count == 0 {
        return unsafe { report::<()>(Err("tidak ada titik".into()), err, err_len) };
    }
    let points = unsafe { std::slice::from_raw_parts(points, count) }.iter().map(|p| (p.x, p.y, p.at_ms)).collect();
    unsafe { report(s.call_unit(Job::Stroke(points)), err, err_len) }
}

/// Satu sampel jari di ruang 0-65535 layar: turun/bergerak bila `touching`,
/// selain itu terangkat.
///
/// # Safety
/// Seperti sx_connect.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_touch(
    s: *mut SxSession,
    touching: bool,
    x: u16,
    y: u16,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    unsafe { report(s.call_unit(Job::Touch { touching, x, y }), err, err_len) }
}

/// Tombol keyboard (usage HID keyboard page) turun/naik.
///
/// # Safety
/// Seperti sx_connect.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_key(s: *mut SxSession, usage: u16, down: bool, err: *mut c_char, err_len: usize) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    unsafe { report(s.call_unit(Job::Key { usage, down }), err, err_len) }
}

/// Tombol hardware (HID usage page dan usage) ditekan-dilepas, `times` kali.
///
/// # Safety
/// Seperti sx_connect.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_button(
    s: *mut SxSession,
    page: u16,
    usage: u16,
    times: u32,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    unsafe { report(s.call_unit(Job::Button { page, usage, times }), err, err_len) }
}

/// Menaruh `text` (UTF-8, NUL-terminated) ke clipboard HP.
///
/// # Safety
/// Seperti sx_connect; `text` C string valid.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_copy(s: *mut SxSession, text: *const c_char, err: *mut c_char, err_len: usize) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    let Some(text) = (unsafe { cstr(text) }) else { return -1 };
    unsafe { report(s.call_unit(Job::Copy(text.to_owned())), err, err_len) }
}

/// Membuka app berdasarkan bundle id.
///
/// # Safety
/// Seperti sx_copy.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_launch(s: *mut SxSession, bundle_id: *const c_char, err: *mut c_char, err_len: usize) -> i32 {
    let Some(s) = (unsafe { s.as_ref() }) else { return -1 };
    let Some(bundle_id) = (unsafe { cstr(bundle_id) }) else { return -1 };
    unsafe { report(s.call_unit(Job::Launch(bundle_id.to_owned())), err, err_len) }
}

/// Uji pair-setup dari HP ini sendiri: pairing file baru ditulis ke `out_path`.
/// `pin` boleh null (dicoba "000000"). 0 sukses, -1 alasan di `err`.
///
/// # Safety
/// `host`/`out_path` NUL-terminated, `pin` juga kecuali null. Blokir sampai
/// selesai; jangan panggil di main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_pair_here(
    host: *const c_char,
    port: u16,
    out_path: *const c_char,
    pin: *const c_char,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let (Some(host), Some(out_path)) = (unsafe { cstr(host) }, unsafe { cstr(out_path) }) else {
        return -1;
    };
    let Ok(host) = host.parse::<IpAddr>() else { return -1 };
    let port = if port == 0 { link::RP_PORT } else { port };
    let pin = unsafe { cstr(pin) }.map(str::to_owned);
    let out_path = Path::new(out_path).to_path_buf();
    let Ok(rt) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return -1;
    };
    let result = rt.block_on(pairing::pair_here(host, port, &out_path, pin));
    unsafe { report(result.map_err(Failed::from), err, err_len) }
}

/// Mengakhiri koneksi sekarang: panggilan yang menunggu, mis. memuat disk image,
/// langsung gagal, begitu juga panggilan berikutnya.
///
/// # Safety
/// `s` dari sx_open dan belum ditutup. Boleh dipanggil selagi thread lain di
/// panggilan di atas.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_cancel(s: *const SxSession) {
    if let Some(s) = unsafe { s.as_ref() } {
        s.stop.send_replace(true);
    }
}

/// Menutup koneksi dan membebaskan sesi. Tidak ada callback setelah kembali.
///
/// # Safety
/// `s` dari sx_open dan tidak dipakai lagi.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sx_close(s: *mut SxSession) {
    if s.is_null() {
        return;
    }
    let mut s = unsafe { Box::from_raw(s) };
    s.tx = None;
    s.stop.send_replace(true);
    if let Some(worker) = s.worker.take() {
        let _ = worker.join();
    }
    s.rt.shutdown_timeout(Duration::from_secs(1));
}

#[cfg(test)]
mod tests {
    use super::*;
    use idevice::remote_pairing::RpPairingFile;

    #[test]
    fn cancel_mengakhiri_connect_yang_menunggu() {
        // Menerima koneksi lalu tidak pernah menjawab.
        let phone = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let path = std::env::temp_dir().join(format!("sx-cancel-{}.plist", std::process::id()));
        std::fs::write(&path, RpPairingFile::generate("test").to_bytes()).unwrap();
        let file = CString::new(path.to_str().unwrap()).unwrap();
        let port = phone.local_addr().unwrap().port();
        let s = unsafe { sx_open(c"127.0.0.1".as_ptr(), port, file.as_ptr(), std::ptr::null(), std::ptr::null_mut(), None) };
        let shared = s as usize;
        let connect = std::thread::spawn(move || {
            let mut err = [0; 64];
            let code = unsafe { sx_connect(shared as *mut SxSession, err.as_mut_ptr(), err.len()) };
            (code, unsafe { CStr::from_ptr(err.as_ptr()) }.to_str().unwrap().to_owned())
        });
        let _link = phone.accept().unwrap();
        assert!(!connect.is_finished());
        let at = std::time::Instant::now();
        unsafe { sx_cancel(s) };
        assert_eq!(connect.join().unwrap(), (-1, "closed".to_owned()));
        unsafe { sx_close(s) };
        assert!(at.elapsed() < Duration::from_secs(5));
        std::fs::remove_file(path).unwrap();
    }
}
