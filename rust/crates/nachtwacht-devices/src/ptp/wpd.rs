//! PTP op Windows via Windows Portable Devices (WPD).
//!
//! Op Windows claimt de MTP/WPD-driver die Windows zelf meelevert elke camera; rechtstreeks over
//! USB praten kan dan alleen door die driver te vervangen. De ondersteunde weg voor eigen
//! PTP-opdrachten is `IPortableDevice::SendCommand` met de opdrachten uit
//! `WPD_CATEGORY_MTP_EXT_VENDOR_OPERATIONS` (WpdMtpExtensions.h):
//!
//! - zonder datafase: `EXECUTE_COMMAND_WITHOUT_DATA_PHASE` → antwoordcode en -parameters;
//! - data lezen: `EXECUTE_COMMAND_WITH_DATA_TO_READ` → transfercontext en totale grootte, dan
//!   `READ_DATA` in blokken tot alles binnen is, dan `END_DATA_TRANSFER` → antwoord;
//! - data schrijven: `EXECUTE_COMMAND_WITH_DATA_TO_WRITE` (met de totale grootte), dan
//!   `WRITE_DATA` in blokken, dan `END_DATA_TRANSFER` → antwoord.
//!
//! WPD opent en sluit de PTP-sessie zelf ([`PtpTransport::manages_session`] is `true`).
//!
//! Opbouw:
//! - `com` (alleen Windows) is de enige plek met `unsafe`: COM, de WPD-interfaces (uit de
//!   `windows`-crate, vtables uit de officiële Win32-metadata), PROPVARIANT en CoTaskMem.
//! - Dit bestand is platformonafhankelijk: foutvertaling, het uitlezen van USB-nummers uit het
//!   apparaat-id, de blokrekenkunde voor grote downloads en de eigen thread per verbinding met
//!   time-out en afbreken. Die delen worden ook op Linux getest (met een nep-camera).
//!
//! **Threads.** Elke geopende verbinding heeft een eigen thread in het multithreaded
//! COM-appartement (MTA): de apparaatbeheerder verhuist de camera tussen threads, en een
//! blokkerende `SendCommand` (een lange download) mag de aanroeper niet laten hangen. De
//! aanroeper wacht hooguit `timeout`; daarna roept een hulpthread `IPortableDevice::Cancel` aan
//! (volgens de documentatie de manier om een lopende `SendCommand` af te breken) en krijgt de
//! aanroeper [`DeviceError::Timeout`]. Komt de afgebroken opdracht binnen `CANCEL_GRACE` (2 s)
//! terug, dan is de verbinding meteen weer bruikbaar; anders meldt de volgende opdracht zonder
//! te wachten dat de camera nog bezig is, tot de oude opdracht klaar is of er opnieuw verbonden
//! wordt.

use super::{PtpData, PtpDeviceEntry, PtpResponse, PtpTransport};
use crate::{DeviceError, Result};
use nachtwacht_i18n::tr;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(windows)]
mod com;
mod shared;

pub(crate) use shared::*;

/// Hoe lang `open()` hooguit wacht.
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
/// Hoe lang `list()` hooguit wacht.
#[cfg_attr(not(windows), allow(dead_code))]
const LIST_TIMEOUT: Duration = Duration::from_secs(8);
/// Na een time-out en `Cancel`: zo lang wachten we nog of de opdracht terugkomt.
const CANCEL_GRACE: Duration = Duration::from_secs(2);
/// Bij sluiten: zo lang wachten we tot de thread de camera losgelaten heeft.
const CLOSE_WAIT: Duration = Duration::from_secs(3);

// ───────────────────────────── Openbaar ─────────────────────────────

/// Alle apparaten die WPD kent (camera's, maar ook telefoons en mediaspelers). Leeg buiten
/// Windows, als WPD ontbreekt of als het opvragen te lang duurt. Blokkeert hooguit enkele
/// seconden en draait in een eigen, kortlevend COM-appartement.
pub fn list() -> Vec<PtpDeviceEntry> {
    #[cfg(windows)]
    {
        let (tx, rx) = mpsc::sync_channel(1);
        let spawned = std::thread::Builder::new()
            .name("wpd-list".into())
            .spawn(move || {
                let r = std::panic::catch_unwind(com::list_devices).unwrap_or_else(|_| Ok(vec![]));
                let _ = tx.send(r);
            });
        if spawned.is_err() {
            return Vec::new();
        }
        match rx.recv_timeout(LIST_TIMEOUT) {
            Ok(Ok(found)) => found.into_iter().map(DeviceStrings::into_entry).collect(),
            _ => Vec::new(),
        }
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// PTP over Windows Portable Devices. `id` is het apparaat-id uit [`list`].
pub struct WpdTransport {
    id: String,
    factory: Factory,
    open_timeout: Duration,
    worker: Option<Worker>,
    /// Antwoordkanaal van een opdracht die na een time-out afgebroken is maar nog niet terug is.
    stale: Option<mpsc::Receiver<Result<PtpResponse>>>,
}

impl WpdTransport {
    pub fn new(id: &str) -> Self {
        Self::with_factory(id, platform_factory())
    }

    pub(crate) fn with_factory(id: &str, factory: Factory) -> Self {
        WpdTransport {
            id: id.to_string(),
            factory,
            open_timeout: OPEN_TIMEOUT,
            worker: None,
            stale: None,
        }
    }

    /// Het apparaat-id waarmee dit transport opent.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl PtpTransport for WpdTransport {
    fn open(&mut self) -> Result<()> {
        if self.worker.is_some() {
            return Ok(());
        }
        self.stale = None;
        self.worker = Some(Worker::start(
            &self.id,
            self.factory.clone(),
            self.open_timeout,
        )?);
        Ok(())
    }

    fn close(&mut self) {
        if let Some(w) = self.worker.take() {
            if self.stale.is_some() {
                // De thread zit nog in een afgebroken opdracht: nog een keer afbreken, dan
                // loslaten (Drop wacht maar kort).
                w.cancel();
            }
        }
        self.stale = None;
    }

    fn is_open(&self) -> bool {
        self.worker.is_some()
    }

    fn manages_session(&self) -> bool {
        true
    }

    fn transact(
        &mut self,
        code: u16,
        params: &[u32],
        data: PtpData<'_>,
        timeout: Duration,
    ) -> Result<PtpResponse> {
        if self.worker.is_none() {
            return Err(not_open());
        }
        if let Some(rx) = &self.stale {
            match rx.try_recv() {
                // De afgebroken opdracht is alsnog klaar: de verbinding is weer vrij.
                Ok(_) => self.stale = None,
                Err(mpsc::TryRecvError::Empty) => return Err(still_busy()),
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.stale = None;
                    self.worker = None;
                    return Err(gone());
                }
            }
        }
        let worker = self.worker.as_ref().ok_or_else(not_open)?;
        let (reply, rx) = mpsc::sync_channel(1);
        let request = Request {
            code,
            params: params.to_vec(),
            data: match data {
                PtpData::None => Phase::None,
                PtpData::In => Phase::In,
                PtpData::Out(bytes) => Phase::Out(bytes.to_vec()),
            },
            reply,
        };
        if worker.send(request).is_err() {
            self.worker = None;
            return Err(gone());
        }
        match rx.recv_timeout(timeout) {
            Ok(r) => return r,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.worker = None;
                return Err(gone());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => worker.cancel(),
        }
        // Afgebroken: geef de opdracht nog even de kans terug te komen.
        match rx.recv_timeout(CANCEL_GRACE) {
            Ok(_) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => self.stale = Some(rx),
            Err(mpsc::RecvTimeoutError::Disconnected) => self.worker = None,
        }
        Err(DeviceError::Timeout(tr!(
            "De camera antwoordde niet binnen {s} s op opdracht {op}; de opdracht is afgebroken",
            s = timeout.as_secs_f32().ceil(),
            op = op_name(code)
        )))
    }
}

impl Drop for WpdTransport {
    fn drop(&mut self) {
        self.close();
    }
}

// ───────────────────────────── Fouten ─────────────────────────────

fn not_open() -> DeviceError {
    DeviceError::NotConnected(tr!("De camera is niet geopend").to_string())
}

fn gone() -> DeviceError {
    DeviceError::Io(
        tr!("De verbinding met de camera via Windows is weggevallen; verbind opnieuw").to_string(),
    )
}

fn still_busy() -> DeviceError {
    DeviceError::Timeout(
        tr!(
            "De camera is nog bezig met een afgebroken opdracht. Blijft dit zo, verbind dan \
             opnieuw met de camera."
        )
        .to_string(),
    )
}

#[cfg_attr(windows, allow(dead_code))]
fn not_supported() -> DeviceError {
    DeviceError::NotSupported(
        tr!("Camera's via Windows Portable Devices werken alleen op Windows").to_string(),
    )
}

// ───────────────────────────── Eigen thread per verbinding ─────────────────────────────

/// Datafase zoals hij naar de thread gaat (de bytes gekopieerd: de aanroeper kan het wachten
/// opgeven terwijl de thread nog bezig is).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Phase {
    None,
    In,
    Out(Vec<u8>),
}

/// De geopende camera; leeft alleen op de eigen thread.
pub(crate) trait Session {
    fn transact(&mut self, code: u16, params: &[u32], data: &Phase) -> Result<PtpResponse>;
}

/// Breekt de lopende opdracht van een [`Session`] af, vanaf een andere thread.
pub(crate) trait Canceller: Send {
    fn cancel(&self);
}

pub(crate) type Opened = (Box<dyn Session>, Box<dyn Canceller>);
/// Opent de camera; draait op de eigen thread van de verbinding.
pub(crate) type Factory = Arc<dyn Fn(&str) -> Result<Opened> + Send + Sync>;

fn platform_factory() -> Factory {
    #[cfg(windows)]
    {
        Arc::new(com::open_device)
    }
    #[cfg(not(windows))]
    {
        Arc::new(|_: &str| Err(not_supported()))
    }
}

struct Request {
    code: u16,
    params: Vec<u32>,
    data: Phase,
    reply: mpsc::SyncSender<Result<PtpResponse>>,
}

type CancelSlot = Arc<Mutex<Option<Box<dyn Canceller>>>>;

fn lock_slot(slot: &CancelSlot) -> std::sync::MutexGuard<'_, Option<Box<dyn Canceller>>> {
    slot.lock().unwrap_or_else(|p| p.into_inner())
}

/// De thread van één geopende verbinding.
struct Worker {
    tx: Option<mpsc::Sender<Request>>,
    /// Gevuld zolang de camera open is; de thread maakt hem leeg vóór hij de camera loslaat.
    cancel: CancelSlot,
    /// Wordt verbroken als de thread klaar is.
    done: mpsc::Receiver<()>,
}

impl Worker {
    fn start(id: &str, factory: Factory, open_timeout: Duration) -> Result<Worker> {
        let (tx, rx) = mpsc::channel::<Request>();
        let (opened_tx, opened_rx) = mpsc::sync_channel::<Result<()>>(1);
        let (done_tx, done) = mpsc::channel::<()>();
        let cancel: CancelSlot = Arc::new(Mutex::new(None));
        let slot = cancel.clone();
        let id = id.to_string();
        std::thread::Builder::new()
            .name(format!("wpd {id}"))
            .spawn(move || {
                let _done = done_tx;
                let opened =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| factory(&id)))
                        .unwrap_or_else(|_| Err(internal_error()));
                let (mut session, canceller) = match opened {
                    Ok(x) => x,
                    Err(e) => {
                        let _ = opened_tx.send(Err(e));
                        return;
                    }
                };
                *lock_slot(&slot) = Some(canceller);
                // Gaf de aanroeper het wachten al op, dan is `tx` weg en eindigt de lus meteen.
                let _ = opened_tx.send(Ok(()));
                while let Ok(req) = rx.recv() {
                    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        session.transact(req.code, &req.params, &req.data)
                    }))
                    .unwrap_or_else(|_| Err(internal_error()));
                    let _ = req.reply.send(r);
                }
                // Eerst de afbreekreferentie weg, dan de camera (en daarmee het appartement).
                drop(lock_slot(&slot).take());
                drop(session);
            })
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        match opened_rx.recv_timeout(open_timeout) {
            Ok(Ok(())) => Ok(Worker {
                tx: Some(tx),
                cancel,
                done,
            }),
            Ok(Err(e)) => Err(e),
            Err(mpsc::RecvTimeoutError::Timeout) => Err(DeviceError::Timeout(tr!(
                "Het openen van de camera duurt langer dan {s} s",
                s = open_timeout.as_secs()
            ))),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(internal_error()),
        }
    }

    fn send(&self, req: Request) -> std::result::Result<(), ()> {
        match &self.tx {
            Some(tx) => tx.send(req).map_err(|_| ()),
            None => Err(()),
        }
    }

    /// Breek de lopende opdracht af vanaf een kortlevende hulpthread; wacht er niet op (ook
    /// `Cancel` zelf kan bij een hangende driver blijven hangen).
    fn cancel(&self) {
        let slot = self.cancel.clone();
        let _ = std::thread::Builder::new()
            .name("wpd-cancel".into())
            .spawn(move || {
                if let Some(c) = lock_slot(&slot).as_ref() {
                    c.cancel();
                }
            });
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Kanaal dicht: de thread maakt zijn opdracht af, laat de camera los en stopt. Hangt
        // hij, dan laten we hem los in plaats van de aanroeper te blokkeren.
        self.tx = None;
        let _ = self.done.recv_timeout(CLOSE_WAIT);
    }
}

fn internal_error() -> DeviceError {
    DeviceError::Io(tr!("Interne fout in het camera-transport").to_string())
}

#[cfg(test)]
mod tests;

#[cfg(all(test, windows))]
mod com_tests;
