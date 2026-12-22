//! De vier gesimuleerde apparaten. Ze zijn dun: alle toestand staat in de gedeelde
//! [`World`](super::World).

use crate::{CoverState, FlatPanel, FlatPanelStatus, LightState, Rotator, RotatorStatus};
use std::sync::MutexGuard;

use chrono::{DateTime, Utc};
use nachtwacht_core::ephem::{norm360, wrap180, Equatorial, Observer};
use nachtwacht_i18n::tr;

use super::frame::{build_frame, FrameMeta, JobInput};
use super::{
    hadec_to_mech, side_for_ha, AfterSlew, CamPhase, ExpState, SlewTarget, World, WorldState,
    GUIDE_RATE_DEG_S, ISO,
};
use crate::{
    Axis, Camera, CameraCaps, CameraState, CameraStatus, Device, DeviceError, DeviceInfo,
    DeviceKind, Equinox, Exposure, FilterWheel, FilterWheelStatus, Focuser, FocuserCaps,
    FocuserStatus, Frame, GainMode, GuideDirection, Mount, MountCaps, MountStatus, PierSide,
    Result, SensorType, TrackingRate,
};

fn info(name: String) -> DeviceInfo {
    DeviceInfo {
        name,
        description: tr!("Ingebouwde simulator van Nightgazer").to_string(),
        driver_info: "Nightgazer sim".into(),
        driver_version: env!("CARGO_PKG_VERSION").into(),
        interface_version: None,
    }
}

fn connect_common(world: &World, kind: DeviceKind, connected: &mut bool) -> Result<()> {
    world.state().check(kind, true)?;
    *connected = true;
    Ok(())
}

// ───────────────────────────── Montering ─────────────────────────────

/// Gesimuleerde Duitse equatoriale montering. Coördinaten in JNow.
pub struct SimMount {
    world: World,
    connected: bool,
}

impl SimMount {
    pub fn new(world: World) -> Self {
        Self {
            world,
            connected: false,
        }
    }

    fn ready(&self) -> Result<MutexGuard<'_, WorldState>> {
        let g = self.world.state();
        g.check(DeviceKind::Mount, self.connected)?;
        Ok(g)
    }

    fn not_parked(g: &WorldState) -> Result<()> {
        if g.mount.parked {
            return Err(DeviceError::Invalid(
                tr!("De montering is geparkeerd").to_string(),
            ));
        }
        Ok(())
    }
}

fn check_radec(ra_h: f64, dec_deg: f64) -> Result<()> {
    if !ra_h.is_finite() || !dec_deg.is_finite() || dec_deg.abs() > 90.0 {
        return Err(DeviceError::Invalid(tr!(
            "Ongeldige positie (RA {ra} u, Dec {dec}°)",
            ra = format!("{ra_h:.3}"),
            dec = format!("{dec_deg:.2}")
        )));
    }
    Ok(())
}

impl Device for SimMount {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Mount
    }
    fn connect(&mut self) -> Result<()> {
        connect_common(&self.world, DeviceKind::Mount, &mut self.connected)
    }
    fn disconnect(&mut self) -> Result<()> {
        self.connected = false;
        Ok(())
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.world.state().check(DeviceKind::Mount, true)?;
        Ok(self.connected)
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        Ok(info(tr!("Simulator-montering").to_string()))
    }
}

impl Mount for SimMount {
    fn caps(&mut self) -> Result<MountCaps> {
        let g = self.ready()?;
        let v = g.cfg.slew_speed_deg_s;
        Ok(MountCaps {
            can_slew: true,
            can_sync: true,
            can_park: true,
            can_unpark: true,
            can_find_home: true,
            can_set_tracking: true,
            can_pulse_guide: true,
            can_report_pier_side: true,
            axis_rates: [vec![(0.0, v)], vec![(0.0, v)]],
            tracking_rates: vec![
                TrackingRate::Sidereal,
                TrackingRate::Lunar,
                TrackingRate::Solar,
                TrackingRate::King,
            ],
        })
    }

    fn status(&mut self) -> Result<MountStatus> {
        let g = self.ready()?;
        let (ra, dec) = g.mount_radec();
        let utc = g.mount_time(g.t);
        let (lat, lon, elev) = g.mount.site;
        let h = Observer::new(lat, lon, elev).horizontal(
            Equatorial {
                ra,
                dec,
                dist_km: 0.0,
            },
            utc,
        );
        Ok(MountStatus {
            ra_h: ra / 15.0,
            dec_deg: dec,
            equinox: Equinox::JNow,
            alt_deg: Some(h.alt),
            az_deg: Some(h.az),
            sidereal_time_h: Some(g.mount_lst(g.t) / 15.0),
            tracking: g.mount.tracking,
            tracking_rate: g.mount.rate,
            slewing: g.mount_moving(),
            parked: g.mount.parked,
            at_home: g.mount.at_home,
            pier_side: g.mount_side(),
            pier_side_estimated: false,
            // pulsen zijn in de simulator ogenblikkelijk
            pulse_guiding: false,
            utc: Some(utc),
            site_lat_deg: Some(lat),
            site_lon_deg: Some(lon),
            site_elevation_m: Some(elev),
        })
    }

    /// Start richten; zet het volgen aan (zoals de meeste monteringen).
    fn slew_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        check_radec(ra_h, dec_deg)?;
        let mut g = self.ready()?;
        Self::not_parked(&g)?;
        let ra = norm360(ra_h * 15.0);
        let ha = g.mount_lst(g.t) - ra;
        let side = side_for_ha(ha);
        g.mark_track();
        let m = &mut g.mount;
        m.slew = Some(SlewTarget::Sky {
            ra,
            dec: dec_deg,
            side,
        });
        m.axis_rate = [0.0; 2];
        m.tracking = true;
        m.at_home = false;
        Ok(())
    }

    fn sync_to(&mut self, ra_h: f64, dec_deg: f64) -> Result<()> {
        check_radec(ra_h, dec_deg)?;
        let mut g = self.ready()?;
        Self::not_parked(&g)?;
        let side = g.mount_side();
        let ha = wrap180(g.mount_lst(g.t) - ra_h * 15.0);
        let (th, de) = hadec_to_mech(ha, dec_deg, side);
        let m = &mut g.mount;
        m.sync = (wrap180(th - m.theta), de - m.delta);
        Ok(())
    }

    fn abort_slew(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        g.mark_track();
        g.mount.slew = None;
        g.mount.axis_rate = [0.0; 2];
        Ok(())
    }

    fn set_tracking(&mut self, on: bool) -> Result<()> {
        let mut g = self.ready()?;
        if on {
            Self::not_parked(&g)?;
        }
        g.mark_track();
        g.mount.tracking = on;
        if on {
            g.mount.at_home = false;
        }
        Ok(())
    }

    fn set_tracking_rate(&mut self, rate: TrackingRate) -> Result<()> {
        let mut g = self.ready()?;
        g.mark_track();
        g.mount.rate = rate;
        Ok(())
    }

    fn park(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        if g.mount.parked {
            return Ok(());
        }
        g.mark_track();
        let m = &mut g.mount;
        m.slew = Some(SlewTarget::Mech {
            theta: 90.0,
            delta: 90.0,
            then: AfterSlew::Park,
        });
        m.axis_rate = [0.0; 2];
        m.tracking = false;
        m.at_home = false;
        Ok(())
    }

    fn unpark(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        g.mount.parked = false;
        Ok(())
    }

    fn find_home(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        Self::not_parked(&g)?;
        g.mark_track();
        let m = &mut g.mount;
        m.slew = Some(SlewTarget::Mech {
            theta: 90.0,
            delta: 90.0,
            then: AfterSlew::Home,
        });
        m.axis_rate = [0.0; 2];
        m.tracking = false;
        m.at_home = false;
        Ok(())
    }

    fn move_axis(&mut self, axis: Axis, rate_deg_s: f64) -> Result<()> {
        let mut g = self.ready()?;
        Self::not_parked(&g)?;
        let max = g.cfg.slew_speed_deg_s;
        if !rate_deg_s.is_finite() || rate_deg_s.abs() > max + 1e-9 {
            return Err(DeviceError::Invalid(tr!(
                "Snelheid {r}°/s is te hoog (hoogstens {max})",
                r = format!("{rate_deg_s:.3}"),
                max = format!("{max:.1}")
            )));
        }
        g.mark_track();
        let m = &mut g.mount;
        m.slew = None;
        m.at_home = false;
        m.axis_rate[match axis {
            Axis::Ra => 0,
            Axis::Dec => 1,
        }] = rate_deg_s;
        Ok(())
    }

    fn pulse_guide(&mut self, dir: GuideDirection, ms: u32) -> Result<()> {
        let mut g = self.ready()?;
        Self::not_parked(&g)?;
        let off = GUIDE_RATE_DEG_S * ms as f64 / 1000.0;
        let m = &mut g.mount;
        let s = if m.delta <= 90.0 { 1.0 } else { -1.0 };
        match dir {
            GuideDirection::North => m.delta += s * off,
            GuideDirection::South => m.delta -= s * off,
            // naar oost: RA omhoog, uurhoek omlaag
            GuideDirection::East => m.theta -= off,
            GuideDirection::West => m.theta += off,
        }
        Ok(())
    }

    fn destination_pier_side(&mut self, ra_h: f64, dec_deg: f64) -> Result<PierSide> {
        check_radec(ra_h, dec_deg)?;
        let g = self.ready()?;
        Ok(side_for_ha(g.mount_lst(g.t) - ra_h * 15.0))
    }

    fn set_site(&mut self, lat_deg: f64, lon_deg: f64, elevation_m: f64) -> Result<()> {
        if !(-90.0..=90.0).contains(&lat_deg) || !(-180.0..=360.0).contains(&lon_deg) {
            return Err(DeviceError::Invalid(tr!("Ongeldige plaats").to_string()));
        }
        let mut g = self.ready()?;
        g.mount.site = (lat_deg, wrap180(lon_deg), elevation_m);
        Ok(())
    }

    fn set_utc(&mut self, t: DateTime<Utc>) -> Result<()> {
        let mut g = self.ready()?;
        let now = g.at(g.t);
        g.mount.utc_offset_s = (t - now).num_microseconds().unwrap_or(0) as f64 * 1e-6;
        Ok(())
    }
}

// ───────────────────────────── Camera ─────────────────────────────

/// Gesimuleerde camera (standaard een Canon 6D: 14 bit, RGGB, ISO 100–6400).
pub struct SimCamera {
    world: World,
    connected: bool,
}

impl SimCamera {
    pub fn new(world: World) -> Self {
        Self {
            world,
            connected: false,
        }
    }

    fn ready(&self) -> Result<MutexGuard<'_, WorldState>> {
        let g = self.world.state();
        g.check(DeviceKind::Camera, self.connected)?;
        Ok(g)
    }
}

fn sensor_temp(g: &WorldState) -> f64 {
    match g.cooler {
        Some(target) if g.cfg.cooled => target,
        _ => g.cfg.temperature_c + if g.cfg.cooled { 2.0 } else { 5.0 },
    }
}

impl Device for SimCamera {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Camera
    }
    fn connect(&mut self) -> Result<()> {
        connect_common(&self.world, DeviceKind::Camera, &mut self.connected)
    }
    fn disconnect(&mut self) -> Result<()> {
        self.connected = false;
        Ok(())
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.world.state().check(DeviceKind::Camera, true)?;
        Ok(self.connected)
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        Ok(info(tr!("Simulatorcamera").to_string()))
    }
}

impl Camera for SimCamera {
    fn caps(&mut self) -> Result<CameraCaps> {
        let g = self.ready()?;
        let c = &g.cfg;
        Ok(CameraCaps {
            width: c.sensor_width,
            height: c.sensor_height,
            pixel_um: (c.pixel_um, c.pixel_um),
            sensor: if c.color {
                SensorType::Rggb
            } else {
                SensorType::Mono
            },
            bayer_offset: (0, 0),
            max_bin: 4,
            exposure_min_s: 0.000_25,
            exposure_max_s: 3600.0,
            gain: GainMode::List(ISO.iter().map(|i| format!("ISO {i}")).collect()),
            offset_range: None,
            can_abort: true,
            can_stop: true,
            can_cool: c.cooled,
            has_shutter: true,
            max_adu: c.max_adu as u32,
            sensor_name: c.camera_name.clone(),
        })
    }

    fn status(&mut self) -> Result<CameraStatus> {
        let g = self.ready()?;
        let (state, progress, ready) = match &g.camera {
            CamPhase::Idle => (CameraState::Idle, None, false),
            CamPhase::Exposing(e) => (
                CameraState::Exposing,
                Some(((g.t - e.start_t) / (e.end_t - e.start_t).max(1e-9)).clamp(0.0, 1.0)),
                false,
            ),
            CamPhase::Ready(_) => (CameraState::Idle, Some(1.0), true),
        };
        Ok(CameraStatus {
            state,
            progress,
            image_ready: ready,
            temperature_c: Some(sensor_temp(&g)),
            cooler_on: g.cfg.cooled.then_some(g.cooler.is_some()),
            cooler_power_pct: g.cfg.cooled.then(|| {
                g.cooler
                    .map_or(0.0, |t| ((g.cfg.temperature_c - t) * 3.0).clamp(0.0, 100.0))
            }),
            gain: Some(g.gain as i32),
            offset: None,
            battery_pct: g.battery_pct,
        })
    }

    fn start_exposure(&mut self, e: &Exposure) -> Result<()> {
        let mut g = self.ready()?;
        if matches!(g.camera, CamPhase::Exposing(_)) {
            return Err(DeviceError::Invalid(
                tr!("De camera is al bezig met een belichting").to_string(),
            ));
        }
        if !e.seconds.is_finite() || !(0.000_25..=3600.0).contains(&e.seconds) {
            return Err(DeviceError::Invalid(tr!(
                "Belichtingstijd {s} s kan niet (0,00025 tot 3600 s)",
                s = e.seconds
            )));
        }
        if !(1..=4).contains(&e.bin) {
            return Err(DeviceError::Invalid(tr!(
                "Binning {b} kan niet (1 tot 4)",
                b = e.bin
            )));
        }
        let (w, h) = (g.cfg.sensor_width, g.cfg.sensor_height);
        let sub = e.subframe.unwrap_or((0, 0, w, h));
        let b = e.bin as u32;
        if sub.2 < b
            || sub.3 < b
            || sub.0 as u64 + sub.2 as u64 > w as u64
            || sub.1 as u64 + sub.3 as u64 > h as u64
        {
            return Err(DeviceError::Invalid(
                tr!("Het deelbeeld valt buiten de sensor").to_string(),
            ));
        }
        let gain = match e.gain {
            None => g.gain,
            Some(i) if i >= 0 && (i as usize) < ISO.len() => i as usize,
            Some(i) => {
                return Err(DeviceError::Invalid(tr!(
                    "Versterking {g} bestaat niet",
                    g = i
                )))
            }
        };
        g.gain = gain;
        g.frames += 1;
        let p = g.true_pointing_at(g.t);
        let st = ExpState {
            start_t: g.t,
            end_t: g.t + e.seconds / g.cfg.time_scale,
            seconds: e.seconds,
            light: e.light && !g.cfg.lens_cap,
            bin: b,
            gain,
            subframe: sub,
            track: vec![p],
            focus_real: g.focuser.real,
            filter: g.wheel.pos,
            temperature: sensor_temp(&g),
            clouds: g.clouds_at(g.t),
            // de rest van het geleiden smeert de sterren uit, als extra seeing
            seeing: g
                .cfg
                .seeing_arcsec
                .hypot(g.guide.map_or(0.0, |(_, rms)| 2.3548 * rms)),
            sky_mag: g.cfg.sky_mag_arcsec2,
            frame_no: g.frames,
        };
        g.camera = CamPhase::Exposing(Box::new(st));
        Ok(())
    }

    fn abort_exposure(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        if matches!(g.camera, CamPhase::Exposing(_)) {
            g.camera = CamPhase::Idle;
        }
        Ok(())
    }

    fn stop_exposure(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        let t = g.t;
        let ts = g.cfg.time_scale;
        let p = g.true_pointing_at(t);
        if let CamPhase::Exposing(mut e) = std::mem::replace(&mut g.camera, CamPhase::Idle) {
            e.end_t = t;
            e.seconds = ((t - e.start_t) * ts).max(0.0);
            e.track.push(p);
            g.camera = CamPhase::Ready(e);
        }
        Ok(())
    }

    fn download(&mut self) -> Result<Frame> {
        let (job, meta) = {
            let mut g = self.ready()?;
            let e = match std::mem::replace(&mut g.camera, CamPhase::Idle) {
                CamPhase::Ready(e) => e,
                other => {
                    g.camera = other;
                    return Err(DeviceError::Invalid(
                        tr!("Er is geen beeld klaar om op te halen").to_string(),
                    ));
                }
            };
            let t_mid = g.at((e.start_t + e.end_t) / 2.0);
            let filter_name = g.cfg.filters.get(e.filter).map(|f| f.0.clone());
            let best = g.best_focus(g.cfg.temperature_c, e.filter);
            let meta = FrameMeta {
                start: g.at(e.start_t),
                cfg: g.cfg.clone(),
                hot: g.hot.clone(),
            };
            let flat_e_per_s = g.flat_brightness_at((e.start_t + e.end_t) / 2.0);
            let job = JobInput {
                e: *e,
                t_mid,
                filter_name,
                best_focus: best,
                flat_e_per_s,
            };
            (job, meta)
        };
        Ok(build_frame(job, meta))
    }

    fn set_cooler(&mut self, on: bool, target_c: Option<f64>) -> Result<()> {
        let mut g = self.ready()?;
        if !g.cfg.cooled {
            return Err(DeviceError::NotSupported(
                tr!("Deze camera heeft geen koeling").to_string(),
            ));
        }
        g.cooler = if on {
            Some(target_c.unwrap_or(-10.0))
        } else {
            None
        };
        Ok(())
    }
}

// ───────────────────────────── Focuser ─────────────────────────────

/// Gesimuleerde absolute focuser met speling en temperatuurcompensatie.
pub struct SimFocuser {
    world: World,
    connected: bool,
}

impl SimFocuser {
    pub fn new(world: World) -> Self {
        Self {
            world,
            connected: false,
        }
    }

    fn ready(&self) -> Result<MutexGuard<'_, WorldState>> {
        let g = self.world.state();
        g.check(DeviceKind::Focuser, self.connected)?;
        Ok(g)
    }
}

impl Device for SimFocuser {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Focuser
    }
    fn connect(&mut self) -> Result<()> {
        connect_common(&self.world, DeviceKind::Focuser, &mut self.connected)
    }
    fn disconnect(&mut self) -> Result<()> {
        self.connected = false;
        Ok(())
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.world.state().check(DeviceKind::Focuser, true)?;
        Ok(self.connected)
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        Ok(info(tr!("Simulatorfocuser").to_string()))
    }
}

impl Focuser for SimFocuser {
    fn caps(&mut self) -> Result<FocuserCaps> {
        let g = self.ready()?;
        Ok(FocuserCaps {
            absolute: true,
            max_step: g.cfg.focuser_max_step,
            max_increment: g.cfg.focuser_max_step,
            step_size_um: Some(g.cfg.focus_step_um),
            temp_comp_available: true,
        })
    }

    fn status(&mut self) -> Result<FocuserStatus> {
        let g = self.ready()?;
        let f = &g.focuser;
        Ok(FocuserStatus {
            position: f.motor.round() as i32,
            moving: f.motor != f.target,
            temperature_c: Some(g.cfg.temperature_c),
            temp_comp: f.temp_comp,
        })
    }

    /// Absolute beweging. Met temperatuurcompensatie aan wordt de nieuwe stand het
    /// vertrekpunt van de compensatie.
    fn move_to(&mut self, position: i32) -> Result<()> {
        let mut g = self.ready()?;
        let max = g.cfg.focuser_max_step;
        if !(0..=max).contains(&position) {
            return Err(DeviceError::Invalid(tr!(
                "Positie {p} valt buiten 0 tot {max}",
                p = position,
                max = max
            )));
        }
        let temp = g.cfg.temperature_c;
        let f = &mut g.focuser;
        f.target = position as f64;
        f.tc_ref = (temp, position as f64);
        Ok(())
    }

    fn halt(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        let temp = g.cfg.temperature_c;
        let f = &mut g.focuser;
        f.target = f.motor;
        f.tc_ref = (temp, f.motor);
        Ok(())
    }

    fn set_temp_comp(&mut self, on: bool) -> Result<()> {
        let mut g = self.ready()?;
        let temp = g.cfg.temperature_c;
        let f = &mut g.focuser;
        f.temp_comp = on;
        f.tc_ref = (temp, f.target);
        Ok(())
    }
}

// ───────────────────────────── Filterwiel ─────────────────────────────

/// Gesimuleerd filterwiel (standaard L, R, G, B, Ha, OIII, SII met focusverschillen).
pub struct SimFilterWheel {
    world: World,
    connected: bool,
}

impl SimFilterWheel {
    pub fn new(world: World) -> Self {
        Self {
            world,
            connected: false,
        }
    }

    fn ready(&self) -> Result<MutexGuard<'_, WorldState>> {
        let g = self.world.state();
        g.check(DeviceKind::FilterWheel, self.connected)?;
        Ok(g)
    }
}

impl Device for SimFilterWheel {
    fn kind(&self) -> DeviceKind {
        DeviceKind::FilterWheel
    }
    fn connect(&mut self) -> Result<()> {
        connect_common(&self.world, DeviceKind::FilterWheel, &mut self.connected)
    }
    fn disconnect(&mut self) -> Result<()> {
        self.connected = false;
        Ok(())
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.world.state().check(DeviceKind::FilterWheel, true)?;
        Ok(self.connected)
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        Ok(info(tr!("Simulatorfilterwiel").to_string()))
    }
}

impl FilterWheel for SimFilterWheel {
    fn status(&mut self) -> Result<FilterWheelStatus> {
        let g = self.ready()?;
        Ok(FilterWheelStatus {
            names: g.cfg.filters.iter().map(|f| f.0.clone()).collect(),
            focus_offsets: g.cfg.filters.iter().map(|f| f.1).collect(),
            position: (g.wheel.remaining_s <= 0.0).then_some(g.wheel.pos),
        })
    }

    fn set_position(&mut self, position: usize) -> Result<()> {
        let mut g = self.ready()?;
        if position >= g.cfg.filters.len() {
            return Err(DeviceError::Invalid(tr!(
                "Filter {n} bestaat niet",
                n = position + 1
            )));
        }
        let t = g.cfg.filter_move_s;
        let wh = &mut g.wheel;
        if wh.remaining_s <= 0.0 && wh.pos == position {
            return Ok(());
        }
        wh.target = position;
        wh.remaining_s = t.max(1e-6);
        Ok(())
    }
}

// ───────────────────────────── Rotator ─────────────────────────────

/// Gesimuleerde rotator: draait het beeld van de camera (zie `World::true_pointing`).
pub struct SimRotator {
    world: World,
    connected: bool,
}

impl SimRotator {
    pub fn new(world: World) -> Self {
        Self {
            world,
            connected: false,
        }
    }

    fn ready(&self) -> Result<MutexGuard<'_, WorldState>> {
        let g = self.world.state();
        g.check(DeviceKind::Rotator, self.connected)?;
        Ok(g)
    }
}

impl Device for SimRotator {
    fn kind(&self) -> DeviceKind {
        DeviceKind::Rotator
    }
    fn connect(&mut self) -> Result<()> {
        connect_common(&self.world, DeviceKind::Rotator, &mut self.connected)
    }
    fn disconnect(&mut self) -> Result<()> {
        self.connected = false;
        Ok(())
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.world.state().check(DeviceKind::Rotator, true)?;
        Ok(self.connected)
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        Ok(info(tr!("Simulatorrotator").to_string()))
    }
}

impl Rotator for SimRotator {
    fn status(&mut self) -> Result<RotatorStatus> {
        let g = self.ready()?;
        let r = &g.rotator;
        Ok(RotatorStatus {
            position_deg: (r.pos + r.sync_offset).rem_euclid(360.0),
            mechanical_deg: Some(r.pos),
            moving: r.pos != r.target,
            reverse: false,
        })
    }

    fn move_to(&mut self, position_deg: f64) -> Result<()> {
        if !position_deg.is_finite() {
            return Err(DeviceError::Invalid(tr!("Ongeldige hoek").to_string()));
        }
        let mut g = self.ready()?;
        let off = g.rotator.sync_offset;
        g.rotator.target = (position_deg - off).rem_euclid(360.0);
        Ok(())
    }

    fn halt(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        g.rotator.target = g.rotator.pos;
        Ok(())
    }

    fn sync(&mut self, position_deg: f64) -> Result<()> {
        let mut g = self.ready()?;
        g.rotator.sync_offset = crate::angle_diff(position_deg, g.rotator.pos);
        Ok(())
    }
}

// ───────────────────────────── Flatpaneel ─────────────────────────────

/// Gesimuleerd flatpaneel met klep: lamp aan geeft de camera een egaal verlicht vlak, klep
/// dicht zonder lamp geeft donker.
pub struct SimFlatPanel {
    world: World,
    connected: bool,
}

impl SimFlatPanel {
    pub fn new(world: World) -> Self {
        Self {
            world,
            connected: false,
        }
    }

    fn ready(&self) -> Result<MutexGuard<'_, WorldState>> {
        let g = self.world.state();
        g.check(DeviceKind::FlatPanel, self.connected)?;
        Ok(g)
    }
}

impl Device for SimFlatPanel {
    fn kind(&self) -> DeviceKind {
        DeviceKind::FlatPanel
    }
    fn connect(&mut self) -> Result<()> {
        connect_common(&self.world, DeviceKind::FlatPanel, &mut self.connected)
    }
    fn disconnect(&mut self) -> Result<()> {
        self.connected = false;
        Ok(())
    }
    fn is_connected(&mut self) -> Result<bool> {
        self.world.state().check(DeviceKind::FlatPanel, true)?;
        Ok(self.connected)
    }
    fn info(&mut self) -> Result<DeviceInfo> {
        Ok(info(tr!("Simulatorflatpaneel").to_string()))
    }
}

impl FlatPanel for SimFlatPanel {
    fn status(&mut self) -> Result<FlatPanelStatus> {
        let g = self.ready()?;
        let p = &g.panel;
        Ok(FlatPanelStatus {
            cover: if p.cover != p.cover_target {
                CoverState::Moving
            } else if p.cover >= 1.0 {
                CoverState::Open
            } else {
                CoverState::Closed
            },
            light: if p.brightness > 0 {
                LightState::Ready
            } else {
                LightState::Off
            },
            brightness: p.brightness,
            max_brightness: super::SIM_PANEL_MAX,
        })
    }

    fn set_light(&mut self, brightness: Option<i32>) -> Result<()> {
        let b = brightness.unwrap_or(0);
        if !(0..=super::SIM_PANEL_MAX).contains(&b) {
            return Err(DeviceError::Invalid(tr!(
                "Helderheid {b} kan niet (0 tot {m})",
                b = b,
                m = super::SIM_PANEL_MAX
            )));
        }
        let mut g = self.ready()?;
        g.panel.brightness = b;
        g.panel_light_changed();
        Ok(())
    }

    fn set_cover(&mut self, open: bool) -> Result<()> {
        let mut g = self.ready()?;
        g.panel.cover_target = if open { 1.0 } else { 0.0 };
        Ok(())
    }

    fn halt_cover(&mut self) -> Result<()> {
        let mut g = self.ready()?;
        g.panel.cover_target = g.panel.cover;
        Ok(())
    }
}
