//! Memuat developer disk image (DDI), tempat layanan kontrol HP tinggal. Xcode
//! memuatnya saat HP dicolok; app ini memuatnya sendiri bila belum ada.
//! App mengunduh file-nya (DiskImage.swift); Apple menandatangani tiap muatan
//! untuk HP ini lewat TSS, jadi internet wajib saat mount.
//!
//! Diadaptasi dari Direct/src/ddi.rs milik droidrun/ios-autopilot
//! (MIT, Copyright (c) 2025 Niels Schmidt); jalur cryptex (iOS 26.4+) dibuang,
//! probe iOS 17 hanya memakai image personalized.

use crate::link::Tunnel;
use idevice::{RsdService, mobile_image_mounter::ImageMounter};
use std::path::Path;
use std::time::Duration;

/// Layanan tujuan tap/ketik/tombol. Datang bersama disk image.
pub const INPUT_SERVICE: &str = "com.apple.coredevice.hid.indigo";

/// Memuat image butuh tanda tangan Apple + unggahan sekitar 20 MB.
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// Memuat image personalized di `dir`, lalu menunggu sampai HP mendaftarkan
/// layanannya.
pub async fn load(tunnel: &mut Tunnel, dir: &Path) -> Result<(), String> {
    let read = |name: &str| std::fs::read(dir.join(name)).map_err(|e| format!("disk image {name}: {e}"));
    let manifest = read("BuildManifest.plist")?;
    let image = read("Image.dmg")?;
    let trustcache = read("Image.dmg.trustcache")?;
    let chip = tunnel
        .handshake
        .properties
        .get("UniqueChipID")
        .and_then(|v| v.as_unsigned_integer())
        .ok_or("disk image: HP tidak memberi chip id")?;
    let mut mounter = ImageMounter::connect_rsd(&mut tunnel.adapter, &mut tunnel.handshake)
        .await
        .map_err(|e| format!("image mounter: {e:?}"))?;
    mounter
        .mount_personalized_rsd(&mut tunnel.adapter, &mut tunnel.handshake, image, trustcache, &manifest, None, chip)
        .await
        .map_err(|e| format!("disk image: {e:?}"))?;
    // HP mendaftarkan layanan image sesaat setelah termuat.
    for _ in 0..20 {
        tunnel.rediscover().await?;
        if tunnel.handshake.services.contains_key(INPUT_SERVICE) {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("disk image termuat, tapi HP tidak mendaftarkan layanan input".into())
}
