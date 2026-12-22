//! De vier ASCOM-apparaten. Elke methode stuurt één opdracht naar de COM-thread en voert daar
//! alle eigenschappen in één keer af; de logica praat alleen met `Session` en `Value`.

use super::*;

macro_rules! ascom_device {
    ($name:ident, $kind:expr, { $($field:ident : $ty:ty = $init:expr),* $(,)? }) => {
        impl $name {
            /// Driver met deze ProgID (bv. `ASCOM.Simulator.Telescope`). Er wordt nog niets
            /// geladen: het driverobject ontstaat bij `connect()`, op de eigen COM-thread.
            pub fn new(progid: &str) -> Self {
                Self::with_factory(progid, platform_factory())
            }

            pub(crate) fn with_factory(progid: &str, factory: Factory) -> Self {
                Self { w: Worker::spawn(progid, factory), $($field: $init),* }
            }

            pub fn progid(&self) -> &str {
                &self.w.progid
            }
        }

        impl Device for $name {
            fn kind(&self) -> DeviceKind {
                $kind
            }
            fn connect(&mut self) -> Result<()> {
                self.w.run("Connected", SLOW, |s| s.connect())
            }
            fn disconnect(&mut self) -> Result<()> {
                self.w.run("Connected", QUICK, |s| s.disconnect())
            }
            fn is_connected(&mut self) -> Result<bool> {
                self.w.run("Connected", QUICK, |s| s.is_connected())
            }
            fn info(&mut self) -> Result<DeviceInfo> {
                self.w.run("Name", QUICK, |s| s.info())
            }
        }
    };
}

// ───────────────────────────── Montering ─────────────────────────────

type Site = (Option<f64>, Option<f64>, Option<f64>);

pub struct AscomMount {
    w: Worker,
    site: Option<Site>,
    /// Laatst gelezen toestand, voor `status()` terwijl parkeren of thuis zoeken loopt.
    last: Option<MountStatus>,
    /// Fout van een parkeer- of thuisopdracht die op de achtergrond liep.
    background: Arc<Mutex<Option<DeviceError>>>,
}

ascom_device!(AscomMount, DeviceKind::Mount, {
    site: Option<Site> = None,
    last: Option<MountStatus> = None,
    background: Arc<Mutex<Option<DeviceError>>> = Arc::new(Mutex::new(None)),
});

fn rate_from(n: i64) -> Option<TrackingRate> {
    Some(match n {
        0 => TrackingRate::Sidereal,
        1 => TrackingRate::Lunar,
        2 => TrackingRate::Solar,
        3 => TrackingRate::King,
        _ => return None,
    })
}

fn rate_number(rate: TrackingRate) -> i64 {
    match rate {
        TrackingRate::Sidereal => 0,
        TrackingRate::Lunar => 1,
        TrackingRate::Solar => 2,
        TrackingRate::King => 3,
    }
}

fn pier_from(n: i64) -> PierSide {
    match n {
        0 => PierSide::East,
        1 => PierSide::West,
        _ => PierSide::Unknown,
    }
}

fn axis_number(axis: Axis) -> i64 {
    match axis {
        Axis::Ra => 0,
        Axis::Dec => 1,
    }
}

fn coords(ra_h: f64, dec_deg: f64) -> [Value; 2] {
    [Value::Float(ra_h), Value::Float(dec_deg)]
}

/// Toegestane snelheden van een as: `AxisRates(as)` geeft een verzameling `IRate`-objecten.
fn axis_rates(s: &Session, axis: i64) -> Result<Vec<(f64, f64)>> {
    let mut out = Vec::new();
    for r in s
        .call("AxisRates", &[Value::Int(axis)])?
        .list("AxisRates")?
    {
        if let Value::Object(o) = r {
            let lo = o.get("Minimum", &[])?.float("Minimum")?;
            let hi = o.get("Maximum", &[])?.float("Maximum")?;
            out.push((lo, hi));
        }
    }
    Ok(out)
}

pub(crate) fn mount_caps(s: &Session) -> Result<MountCaps> {
    let can = |name: &str| -> Result<bool> { Ok(opt(s.bool(name))?.unwrap_or(false)) };
    let mut rates: [Vec<(f64, f64)>; 2] = [Vec::new(), Vec::new()];
    for (i, r) in rates.iter_mut().enumerate() {
        let ok = opt(s
            .call("CanMoveAxis", &[Value::Int(i as i64)])
            .and_then(|v| v.bool("CanMoveAxis")))?
        .unwrap_or(false);
        if ok {
            // Een verzameling die we niet kunnen lezen: geen asbewegingen aanbieden.
            *r = opt(axis_rates(s, i as i64))?.unwrap_or_default();
        }
    }
    let tracking_rates: Vec<TrackingRate> =
        opt(s.get("TrackingRates").and_then(|v| v.list("TrackingRates")))?
            .unwrap_or_default()
            .iter()
            .filter_map(|v| v.int("TrackingRates").ok().and_then(rate_from))
            .collect();
    Ok(MountCaps {
        can_slew: can("CanSlewAsync")?,
        can_sync: can("CanSync")?,
        can_park: can("CanPark")?,
        can_unpark: can("CanUnpark")?,
        can_find_home: can("CanFindHome")?,
        can_set_tracking: can("CanSetTracking")?,
        can_pulse_guide: can("CanPulseGuide")?,
        can_report_pier_side: opt(s.int("SideOfPier"))?.is_some(),
        axis_rates: rates,
        // Niet te lezen of leeg: siderisch kan elke montering.
        tracking_rates: if tracking_rates.is_empty() {
            vec![TrackingRate::Sidereal]
        } else {
            tracking_rates
        },
    })
}

pub(crate) fn mount_status(s: &Session, site: Option<Site>) -> Result<(MountStatus, Site)> {
    let site = match site {
        Some(x) => x,
        None => (
            opt(s.float("SiteLatitude"))?,
            opt(s.float("SiteLongitude"))?,
            opt(s.float("SiteElevation"))?,
        ),
    };
    let equinox = match opt(s.int("EquatorialSystem"))? {
        Some(1) | None => Equinox::JNow,
        Some(2) => Equinox::J2000,
        Some(_) => Equinox::Other,
    };
    let st = MountStatus {
        ra_h: s.float("RightAscension")?,
        dec_deg: s.float("Declination")?,
        equinox,
        alt_deg: opt(s.float("Altitude"))?,
        az_deg: opt(s.float("Azimuth"))?,
        sidereal_time_h: opt(s.float("SiderealTime"))?,
        tracking: opt(s.bool("Tracking"))?.unwrap_or(false),
        tracking_rate: opt(s.int("TrackingRate"))?
            .and_then(rate_from)
            .unwrap_or_default(),
        slewing: opt(s.bool("Slewing"))?.unwrap_or(false),
        parked: opt(s.bool("AtPark"))?.unwrap_or(false),
        at_home: opt(s.bool("AtHome"))?.unwrap_or(false),
        pier_side: opt(s.int("SideOfPier"))?.map(pier_from).unwrap_or_default(),
        pier_side_estimated: false,
        pulse_guiding: opt(s.bool("IsPulseGuiding"))?.unwrap_or(false),
        utc: opt(s.get("UTCDate").and_then(|v| v.date("UTCDate")))?,
        site_lat_deg: site.0,
        site_lon_deg: site.1,
        site_elevation_m: site.2,
    };
    Ok((st, site))
}

pub(crate) fn mount_abort(s: &Session) -> Result<()> {
    // Eerst de assen: AbortSlew stopt bij sommige drivers een MoveAxis niet. Een driver zonder
    // MoveAxis of een geparkeerde montering is hier geen fout.
    for axis in 0..2 {
        opt(s.call("MoveAxis", &[Value::Int(axis), Value::Float(0.0)]))?;
    }
    match s.call("AbortSlew", &[]) {
        Err(DeviceError::Invalid(_)) => Ok(()),
        r => r.map(|_| ()),
    }
}

impl AscomMount {
    fn start_background(&mut self, name: &'static str) {
        self.w.background(name, self.background.clone(), move |s| {
            s.call(name, &[]).map(|_| ())
        });
    }
}

impl Mount for AscomMount {
    fn caps(&mut self) -> Result<MountCaps> {
        self.w.run("caps", QUICK, |s| mount_caps(s))
    }

    fn status(&mut self) -> Result<MountStatus> {
        if let Some(e) = self.background.lock().ok().and_then(|mut s| s.take()) {
            return Err(e);
        }
        if self.w.busy_in_background() {
            if let Some(last) = &self.last {
                // De COM-thread wacht op Park/FindHome: de montering beweegt.
                return Ok(MountStatus {
                    slewing: true,
                    ..last.clone()
                });
            }
        }
        let site = self.site;
        let (st, site) = self
            .w
            .run("status", QUICK, move |s| mount_status(s, site))?;
        self.site = Some(site);
        self.last = Some(st.clone());
        Ok(st)
    }

    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        self.w.run("SlewToCoordinatesAsync", QUICK, move |s| {
            s.call("SlewToCoordinatesAsync", &coords(ra_h, dec_deg))
                .map(|_| ())
        })
    }

    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        self.w.run("SyncToCoordinates", QUICK, move |s| {
            s.call("SyncToCoordinates", &coords(ra_h, dec_deg))
                .map(|_| ())
        })
    }

    fn abort_slew(&mut self) -> Result<()> {
        self.w.run_always("AbortSlew", QUICK, |s| mount_abort(s))
    }

    fn set_tracking(&mut self, on: bool) -> Result<()> {
        self.w.run("Tracking", QUICK, move |s| {
            s.put("Tracking", Value::Bool(on))
        })
    }

    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()> {
        let n = rate_number(rate);
        self.w.run("TrackingRate", QUICK, move |s| {
            s.put("TrackingRate", Value::Int(n))
        })
    }

    fn park(&mut self) -> Result<()> {
        self.start_background("Park");
        Ok(())
    }

    fn unpark(&mut self) -> Result<()> {
        self.w
            .run("Unpark", SLOW, |s| s.call("Unpark", &[]).map(|_| ()))
    }

    fn find_home(&mut self) -> Result<()> {
        self.start_background("FindHome");
        Ok(())
    }

    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()> {
        let n = axis_number(axis);
        self.w.run("MoveAxis", QUICK, move |s| {
            s.call("MoveAxis", &[Value::Int(n), Value::Float(rate_deg_s)])
                .map(|_| ())
        })
    }

    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()> {
        let n = match dir {
            GuideDirection::North => 0,
            GuideDirection::South => 1,
            GuideDirection::East => 2,
            GuideDirection::West => 3,
        };
        // Sommige drivers keren pas na de puls terug.
        let timeout = QUICK + Duration::from_millis(ms as u64);
        self.w.run("PulseGuide", timeout, move |s| {
            s.call("PulseGuide", &[Value::Int(n), Value::Int(ms as i64)])
                .map(|_| ())
        })
    }

    fn destination_pier_side(&mut self, ra_h: f64, dec_deg: f64) -> Result<PierSide> {
        self.w.run("DestinationSideOfPier", QUICK, move |s| {
            let v = s.call("DestinationSideOfPier", &coords(ra_h, dec_deg))?;
            Ok(pier_from(v.int("DestinationSideOfPier").unwrap_or(-1)))
        })
    }

    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Result<()> {
        self.site = None;
        self.w.run("SiteLatitude", QUICK, move |s| {
            s.put("SiteLatitude", Value::Float(lat_deg))?;
            s.put("SiteLongitude", Value::Float(lon_deg))?;
            // Niet elke montering kent een hoogte.
            opt(s.put("SiteElevation", Value::Float(elevation_m)))?;
            Ok(())
        })
    }

    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()> {
        let d = utc_to_ole(t);
        self.w
            .run("UTCDate", QUICK, move |s| s.put("UTCDate", Value::Date(d)))
    }
}

// ───────────────────────────── Camera ─────────────────────────────

pub struct AscomCamera {
    w: Worker,
    caps: Option<CameraCaps>,
    last: Option<(Exposure, DateTime<Utc>)>,
    name: String,
}

ascom_device!(AscomCamera, DeviceKind::Camera, {
    caps: Option<CameraCaps> = None,
    last: Option<(Exposure, DateTime<Utc>)> = None,
    name: String = String::new(),
});

pub(crate) fn camera_caps(s: &Session) -> Result<(CameraCaps, String)> {
    let sensor = match opt(s.int("SensorType"))? {
        Some(0) | None => SensorType::Mono,
        Some(1) => SensorType::Color,
        Some(2) => SensorType::Rggb,
        Some(_) => SensorType::Other,
    };
    // Gains is in COM een ArrayList (verzameling), bij sommige drivers een array.
    let gains: Option<Vec<String>> = opt(s.get("Gains").and_then(|v| {
        v.list("Gains")?
            .iter()
            .map(|g| g.string("Gains"))
            .collect::<Result<Vec<_>>>()
    }))?;
    let gain = match gains {
        Some(list) if !list.is_empty() => GainMode::List(list),
        _ => match (opt(s.i32("GainMin"))?, opt(s.i32("GainMax"))?) {
            (Some(min), Some(max)) => GainMode::Range { min, max },
            _ => GainMode::None,
        },
    };
    let offset_range = match (opt(s.i32("OffsetMin"))?, opt(s.i32("OffsetMax"))?) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    };
    let bayer = |name: &str| -> Result<u8> { Ok(opt(s.int(name))?.unwrap_or(0).clamp(0, 1) as u8) };
    let caps = CameraCaps {
        width: s.int("CameraXSize")?.clamp(0, u32::MAX as i64) as u32,
        height: s.int("CameraYSize")?.clamp(0, u32::MAX as i64) as u32,
        pixel_um: (
            opt(s.float("PixelSizeX"))?.unwrap_or(0.0),
            opt(s.float("PixelSizeY"))?.unwrap_or(0.0),
        ),
        sensor,
        bayer_offset: if sensor == SensorType::Rggb {
            (bayer("BayerOffsetX")?, bayer("BayerOffsetY")?)
        } else {
            (0, 0)
        },
        max_bin: opt(s.int("MaxBinX"))?.unwrap_or(1).clamp(1, 255) as u8,
        exposure_min_s: opt(s.float("ExposureMin"))?.unwrap_or(0.0),
        exposure_max_s: opt(s.float("ExposureMax"))?.unwrap_or(3600.0),
        gain,
        offset_range,
        can_abort: opt(s.bool("CanAbortExposure"))?.unwrap_or(false),
        can_stop: opt(s.bool("CanStopExposure"))?.unwrap_or(false),
        can_cool: opt(s.bool("CanSetCCDTemperature"))?.unwrap_or(false),
        has_shutter: opt(s.bool("HasShutter"))?.unwrap_or(false),
        max_adu: opt(s.int("MaxADU"))?
            .unwrap_or(65_535)
            .clamp(1, u32::MAX as i64) as u32,
        sensor_name: opt(s.string("SensorName"))?.unwrap_or_default(),
    };
    let name = opt(s.string("Name"))?.unwrap_or_default();
    Ok((caps, name))
}

pub(crate) fn camera_status(s: &Session) -> Result<CameraStatus> {
    let state = match s.int("CameraState")? {
        0 => CameraState::Idle,
        1 => CameraState::Waiting,
        2 => CameraState::Exposing,
        3 => CameraState::Reading,
        4 => CameraState::Download,
        _ => CameraState::Error,
    };
    Ok(CameraStatus {
        state,
        progress: opt(s.float("PercentCompleted"))?.map(|p| (p / 100.0).clamp(0.0, 1.0)),
        image_ready: opt(s.bool("ImageReady"))?.unwrap_or(false),
        temperature_c: opt(s.float("CCDTemperature"))?,
        cooler_on: opt(s.bool("CoolerOn"))?,
        cooler_power_pct: opt(s.float("CoolerPower"))?,
        gain: opt(s.i32("Gain"))?,
        offset: opt(s.i32("Offset"))?,
        battery_pct: None,
    })
}

pub(crate) fn camera_start(s: &Session, caps: &CameraCaps, e: &Exposure) -> Result<u8> {
    let bin = e.bin.clamp(1, caps.max_bin.max(1));
    // Camera's zonder binning weigeren soms het zetten ervan; bij 1×1 maakt dat niet uit.
    for name in ["BinX", "BinY"] {
        let r = s.put(name, Value::Short(bin as i16));
        if bin > 1 {
            r?;
        } else {
            opt(r)?;
        }
    }
    // Het deelbeeld gaat in gebinde pixels.
    let b = bin as u32;
    let (x, y, w, h) = e.subframe.unwrap_or((0, 0, caps.width, caps.height));
    let frame = [
        ("StartX", x / b),
        ("StartY", y / b),
        ("NumX", (w / b).max(1)),
        ("NumY", (h / b).max(1)),
    ];
    for (name, v) in frame {
        s.put(name, Value::Int(v as i64))?;
    }
    if let Some(g) = e.gain {
        s.put(
            "Gain",
            Value::Short(g.clamp(i16::MIN as i32, i16::MAX as i32) as i16),
        )?;
    }
    if let Some(o) = e.offset {
        s.put("Offset", Value::Int(o as i64))?;
    }
    s.call(
        "StartExposure",
        &[Value::Float(e.seconds), Value::Bool(e.light)],
    )?;
    Ok(bin)
}

/// Wat `download()` naast de pixels uit de driver leest.
pub(crate) struct Extras {
    start: Option<DateTime<Utc>>,
    duration: Option<f64>,
    gain: Option<i32>,
    offset: Option<i32>,
    temperature_c: Option<f64>,
}

pub(crate) fn camera_fetch(s: &Session, expected: (usize, usize)) -> Result<(Pixels, Extras)> {
    let px = fix_orientation(s.d()?.image("ImageArray")?, expected);
    let extras = Extras {
        start: opt(s.get("LastExposureStartTime"))?
            .and_then(|v| v.date("LastExposureStartTime").ok()),
        duration: opt(s.float("LastExposureDuration"))?,
        gain: opt(s.i32("Gain"))?,
        offset: opt(s.i32("Offset"))?,
        temperature_c: opt(s.float("CCDTemperature"))?,
    };
    Ok((px, extras))
}

pub(crate) fn build_frame(
    caps: &CameraCaps,
    last: Option<(Exposure, DateTime<Utc>)>,
    px: Pixels,
    x: Extras,
    camera_name: String,
) -> Result<Frame> {
    let (w, h, planes, data) = px;
    let (exp, started) = last.unwrap_or_else(|| (Exposure::default(), Utc::now()));
    let (sensor, channels) = match planes {
        1 => (
            // Een gebind Bayer-beeld heeft geen bruikbaar patroon meer.
            if caps.sensor == SensorType::Color || (caps.sensor == SensorType::Rggb && exp.bin > 1)
            {
                SensorType::Mono
            } else {
                caps.sensor
            },
            1,
        ),
        3 => (SensorType::Color, 3),
        _ => return Err(wrong_type("ImageArray")),
    };
    if w == 0 || h == 0 || data.len() != w * h * planes {
        return Err(wrong_type("ImageArray"));
    }
    let sub = exp.subframe.unwrap_or((0, 0, 0, 0));
    Ok(Frame {
        width: w as u32,
        height: h as u32,
        channels,
        data,
        sensor,
        bayer_offset: (
            (caps.bayer_offset.0 + (sub.0 % 2) as u8) % 2,
            (caps.bayer_offset.1 + (sub.1 % 2) as u8) % 2,
        ),
        exposure_s: x.duration.unwrap_or(exp.seconds),
        start: x.start.unwrap_or(started),
        light: exp.light,
        bin: exp.bin,
        gain: x.gain.or(exp.gain),
        offset: x.offset.or(exp.offset),
        temperature_c: x.temperature_c,
        pixel_um: (
            caps.pixel_um.0 * exp.bin as f64,
            caps.pixel_um.1 * exp.bin as f64,
        ),
        camera_name,
        raw_file: None,
    })
}

impl AscomCamera {
    fn cached_caps(&mut self) -> Result<CameraCaps> {
        match &self.caps {
            Some(c) => Ok(c.clone()),
            None => self.caps(),
        }
    }
}

impl Camera for AscomCamera {
    fn caps(&mut self) -> Result<CameraCaps> {
        let (caps, name) = self.w.run("caps", QUICK, |s| camera_caps(s))?;
        self.name = name;
        self.caps = Some(caps.clone());
        Ok(caps)
    }

    fn status(&mut self) -> Result<CameraStatus> {
        self.w.run("CameraState", QUICK, |s| camera_status(s))
    }

    fn start_exposure(&mut self, e: &Exposure) -> Result<()> {
        let caps = self.cached_caps()?;
        let exp = e.clone();
        let start = Utc::now();
        // Sommige drivers keren pas na de belichting terug.
        let timeout = QUICK + Duration::from_secs_f64(e.seconds.clamp(0.0, 86_400.0));
        let bin = self.w.run("StartExposure", timeout, move |s| {
            camera_start(s, &caps, &exp)
        })?;
        self.last = Some((Exposure { bin, ..e.clone() }, start));
        Ok(())
    }

    fn abort_exposure(&mut self) -> Result<()> {
        self.w.run_always("AbortExposure", QUICK, |s| {
            s.call("AbortExposure", &[]).map(|_| ())
        })
    }

    fn stop_exposure(&mut self) -> Result<()> {
        self.w.run_always("StopExposure", QUICK, |s| {
            s.call("StopExposure", &[]).map(|_| ())
        })
    }

    fn download(&mut self) -> Result<Frame> {
        let caps = self.cached_caps()?;
        let last = self.last.clone();
        let expected = match &last {
            Some((e, _)) => {
                let b = e.bin.max(1) as u32;
                let (_, _, w, h) = e.subframe.unwrap_or((0, 0, caps.width, caps.height));
                ((w / b).max(1) as usize, (h / b).max(1) as usize)
            }
            None => (caps.width as usize, caps.height as usize),
        };
        let (px, extras) = self
            .w
            .run("ImageArray", IMAGE, move |s| camera_fetch(s, expected))?;
        build_frame(&caps, last, px, extras, self.name.clone())
    }

    fn set_cooler(&mut self, on: bool, target_c: Option<f64>) -> Result<()> {
        self.w.run("CoolerOn", QUICK, move |s| {
            if let Some(t) = target_c {
                s.put("SetCCDTemperature", Value::Float(t))?;
            }
            s.put("CoolerOn", Value::Bool(on))
        })
    }
}

// ───────────────────────────── Focuser ─────────────────────────────

pub struct AscomFocuser {
    w: Worker,
}

ascom_device!(AscomFocuser, DeviceKind::Focuser, {});

pub(crate) fn focuser_caps(s: &Session) -> Result<FocuserCaps> {
    let max_step = opt(s.i32("MaxStep"))?.unwrap_or(0);
    Ok(FocuserCaps {
        absolute: opt(s.bool("Absolute"))?.unwrap_or(true),
        max_step,
        max_increment: opt(s.i32("MaxIncrement"))?.unwrap_or(max_step),
        step_size_um: opt(s.float("StepSize"))?,
        temp_comp_available: opt(s.bool("TempCompAvailable"))?.unwrap_or(false),
    })
}

pub(crate) fn focuser_status(s: &Session) -> Result<FocuserStatus> {
    Ok(FocuserStatus {
        position: opt(s.i32("Position"))?.unwrap_or(0),
        moving: s.bool("IsMoving")?,
        temperature_c: opt(s.float("Temperature"))?,
        temp_comp: opt(s.bool("TempComp"))?.unwrap_or(false),
    })
}

impl Focuser for AscomFocuser {
    fn caps(&mut self) -> Result<FocuserCaps> {
        self.w.run("caps", QUICK, |s| focuser_caps(s))
    }

    fn status(&mut self) -> Result<FocuserStatus> {
        self.w.run("Position", QUICK, |s| focuser_status(s))
    }

    fn move_to(&mut self, position: i32) -> Result<()> {
        // Move hoort direct terug te keren; oudere drivers wachten tot de focuser stilstaat.
        self.w.run("Move", SLOW, move |s| {
            s.call("Move", &[Value::Int(position as i64)]).map(|_| ())
        })
    }

    fn halt(&mut self) -> Result<()> {
        self.w
            .run_always("Halt", QUICK, |s| s.call("Halt", &[]).map(|_| ()))
    }

    fn set_temp_comp(&mut self, on: bool) -> Result<()> {
        self.w.run("TempComp", QUICK, move |s| {
            s.put("TempComp", Value::Bool(on))
        })
    }
}

// ───────────────────────────── Filterwiel ─────────────────────────────

pub struct AscomFilterWheel {
    w: Worker,
}

ascom_device!(AscomFilterWheel, DeviceKind::FilterWheel, {});

pub(crate) fn filterwheel_status(s: &Session) -> Result<FilterWheelStatus> {
    let names: Vec<String> = opt(s.get("Names").and_then(|v| {
        v.list("Names")?
            .iter()
            .map(|n| n.string("Names"))
            .collect::<Result<Vec<_>>>()
    }))?
    .unwrap_or_default();
    let pos = s.int("Position")?;
    let offsets: Option<Vec<i32>> = opt(s.get("FocusOffsets").and_then(|v| {
        v.list("FocusOffsets")?
            .iter()
            .map(|n| n.i32("FocusOffsets"))
            .collect::<Result<Vec<_>>>()
    }))?;
    Ok(FilterWheelStatus {
        focus_offsets: offsets.unwrap_or_else(|| vec![0; names.len()]),
        names,
        position: usize::try_from(pos).ok(),
    })
}

impl FilterWheel for AscomFilterWheel {
    fn status(&mut self) -> Result<FilterWheelStatus> {
        self.w.run("Position", QUICK, |s| filterwheel_status(s))
    }

    fn set_position(&mut self, position: usize) -> Result<()> {
        let p = i16::try_from(position).map_err(|_| wrong_type("Position"))?;
        // Hoort direct terug te keren; sommige drivers wachten tot het filter op zijn plek is.
        self.w.run("Position", SLOW, move |s| {
            s.put("Position", Value::Short(p))
        })
    }
}

// ───────────────────────────── Rotator ─────────────────────────────

pub struct AscomRotator {
    w: Worker,
}

ascom_device!(AscomRotator, DeviceKind::Rotator, {});

pub(crate) fn rotator_status(s: &Session) -> Result<RotatorStatus> {
    Ok(RotatorStatus {
        position_deg: s.float("Position")?,
        // IRotatorV3; oudere drivers kennen dit niet
        mechanical_deg: opt(s.float("MechanicalPosition"))?,
        moving: s.bool("IsMoving")?,
        reverse: opt(s.bool("Reverse"))?.unwrap_or(false),
    })
}

impl Rotator for AscomRotator {
    fn status(&mut self) -> Result<RotatorStatus> {
        self.w.run("Position", QUICK, |s| rotator_status(s))
    }

    fn move_to(&mut self, position_deg: f64) -> Result<()> {
        let p = position_deg.rem_euclid(360.0);
        // MoveAbsolute hoort direct terug te keren; oudere drivers wachten tot hij stilstaat.
        self.w.run("MoveAbsolute", SLOW, move |s| {
            s.call("MoveAbsolute", &[Value::Float(p)]).map(|_| ())
        })
    }

    fn halt(&mut self) -> Result<()> {
        self.w
            .run_always("Halt", QUICK, |s| s.call("Halt", &[]).map(|_| ()))
    }

    fn sync(&mut self, position_deg: f64) -> Result<()> {
        let p = position_deg.rem_euclid(360.0);
        self.w.run("Sync", QUICK, move |s| {
            s.call("Sync", &[Value::Float(p)]).map(|_| ())
        })
    }
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

pub struct AscomFlatPanel {
    w: Worker,
}

ascom_device!(AscomFlatPanel, DeviceKind::FlatPanel, {});

pub(crate) fn flat_panel_status(s: &Session) -> Result<FlatPanelStatus> {
    let light = crate::alpaca::light_state(s.int("CalibratorState")?);
    let has_light = light != LightState::NotPresent;
    Ok(FlatPanelStatus {
        cover: crate::alpaca::cover_state(s.int("CoverState")?),
        light,
        brightness: if has_light {
            opt(s.i32("Brightness"))?.unwrap_or(0)
        } else {
            0
        },
        max_brightness: if has_light {
            opt(s.i32("MaxBrightness"))?.unwrap_or(0)
        } else {
            0
        },
    })
}

impl FlatPanel for AscomFlatPanel {
    fn status(&mut self) -> Result<FlatPanelStatus> {
        self.w.run("CoverState", QUICK, |s| flat_panel_status(s))
    }

    fn set_light(&mut self, brightness: Option<i32>) -> Result<()> {
        self.w.run("CalibratorOn", SLOW, move |s| match brightness {
            Some(b) => s
                .call("CalibratorOn", &[Value::Int(b.max(0) as i64)])
                .map(|_| ()),
            None => s.call("CalibratorOff", &[]).map(|_| ()),
        })
    }

    fn set_cover(&mut self, open: bool) -> Result<()> {
        self.w.run("OpenCover", SLOW, move |s| {
            s.call(if open { "OpenCover" } else { "CloseCover" }, &[])
                .map(|_| ())
        })
    }

    fn halt_cover(&mut self) -> Result<()> {
        self.w
            .run_always("HaltCover", QUICK, |s| s.call("HaltCover", &[]).map(|_| ()))
    }
}
