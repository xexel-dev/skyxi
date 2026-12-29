//! Pair-setup dari dalam app: membuat RemotePairing file baru dengan menghubungi
//! layanan pairing HP ini sendiri lewat tunnel lokal (LocalDevVPN, 10.7.0.1).
//!
//! Ini titik paling rawan probe iOS 17: belum diketahui apakah iOS 17.5.1
//! menerima pair-setup dari HP itu sendiri dan menampilkan PIN/Trust. Autopilot
//! memilih pairing dari Mac untuk iOS < 27; idevice tools membuktikan pair-setup
//! lewat TCP _remotepairing._tcp dari komputer lain (pair_rsd_ios.rs
//! wifi_pair_flow). Kalau jalur ini gagal, fallback-nya tool pairing di komputer
//! lalu pairing file diimpor ke app lewat Files.
//!
//! Pairing file hasil di sini adalah file RemotePairing, BUKAN lockdown pairing
//! file SideStore/StikDebug — tidak bisa saling ganti.

use crate::link::RP_HOST;
use idevice::remote_pairing::{RemotePairingClient, RpPairingFile, RpPairingSocket};
use std::net::IpAddr;
use std::path::Path;
use std::time::Duration;
use tokio::net::TcpStream;

/// Pair-setup bisa menunggu user menekan Trust / memasukkan PIN di HP.
pub const PAIR_TIMEOUT: Duration = Duration::from_secs(90);

/// Membuat pairing file baru di `out_path`. `pin` None dicoba "000000".
pub async fn pair_here(host: IpAddr, port: u16, out_path: &Path, pin: Option<String>) -> Result<(), String> {
    let work = async {
        let stream = TcpStream::connect((host, port)).await.map_err(|e| format!("pairing service: {e}"))?;
        let mut file = RpPairingFile::generate(RP_HOST);
        let mut client = RemotePairingClient::new(RpPairingSocket::new(stream), RP_HOST);
        let pin = std::sync::Arc::new(pin.unwrap_or_else(|| "000000".to_string()));
        client
            .connect(&mut file, move || {
                let pin = pin.clone();
                async move { (*pin).clone() }
            })
            .await
            .map_err(|e| format!("pair setup: {e:?}"))?;
        file.write_to_file(out_path).await.map_err(|e| format!("pairing file: {e:?}"))?;
        // Pairing file = kunci kontrol penuh HP; kunci izinnya bila platform bisa.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(out_path, std::fs::Permissions::from_mode(0o600));
        }
        Ok::<(), String>(())
    };
    tokio::time::timeout(PAIR_TIMEOUT, work)
        .await
        .map_err(|_| "pair setup: timeout menunggu HP (Trust/PIN tidak dijawab?)".to_string())?
}
