//! Koppeling met NINA via de plugin "Advanced API" (v2), zoals `astroassist/nina.py`.
//!
//! In NINA: Plugins > Available > "Advanced API", API aan (poort 1888).
//! Documentatie: <https://github.com/christian-photo/ninaAPI>

use nachtwacht_i18n::tr;
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct NinaError(pub String);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct NinaStatus {
    pub version: String,
    pub camera: Option<Value>,
    pub mount: Option<Value>,
    pub guider: Option<Value>,
    pub focuser: Option<Value>,
}

pub struct NinaClient {
    pub base: String,
    agent: ureq::Agent,
}

/// Haal het `Response`-deel uit een antwoord van de Advanced API.
pub fn unwrap_response(data: &Value, status: u16) -> Result<Value, NinaError> {
    if !data["Success"].as_bool().unwrap_or(false) {
        let err = data["Error"]
            .as_str()
            .filter(|e| !e.is_empty())
            .map(String::from);
        return Err(NinaError(
            err.unwrap_or_else(|| tr!("NINA gaf fout {status}", status = status)),
        ));
    }
    Ok(data["Response"].clone())
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

impl NinaClient {
    pub fn new(host: &str, port: u16) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(5)))
            .http_status_as_error(false)
            .build()
            .into();
        Self {
            base: format!("http://{host}:{port}/v2/api"),
            agent,
        }
    }

    fn get(&self, path: &str, params: &[(&str, String)]) -> Result<Value, NinaError> {
        let mut req = self.agent.get(format!("{}{path}", self.base));
        for (k, v) in params {
            req = req.query(*k, v);
        }
        let mut resp = req.call().map_err(|e| {
            NinaError(tr!(
                "NINA niet bereikbaar op {a} ({e}). Draait NINA met de Advanced API-plugin aan?",
                a = self.base,
                e = e
            ))
        })?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| NinaError(e.to_string()))?;
        let data: Value = serde_json::from_str(&text).map_err(|_| {
            NinaError(tr!(
                "Onverwacht antwoord van NINA ({status})",
                status = status
            ))
        })?;
        unwrap_response(&data, status)
    }

    pub fn version(&self) -> Result<String, NinaError> {
        Ok(as_text(&self.get("/version", &[])?))
    }

    pub fn info(&self, device: &str) -> Result<Value, NinaError> {
        self.get(&format!("/equipment/{device}/info"), &[])
    }

    pub fn status(&self) -> Result<NinaStatus, NinaError> {
        Ok(NinaStatus {
            version: self.version()?,
            camera: self.info("camera").ok(),
            mount: self.info("mount").ok(),
            guider: self.info("guider").ok(),
            focuser: self.info("focuser").ok(),
        })
    }

    pub fn action(&self, a: Action) -> Result<String, NinaError> {
        let path = match a {
            Action::SequenceStart => "/sequence/start",
            Action::SequenceStop => "/sequence/stop",
            Action::GuiderStart => "/equipment/guider/start",
            Action::GuiderStop => "/equipment/guider/stop",
            Action::MountUnpark => "/equipment/mount/unpark",
            Action::MountPark => "/equipment/mount/park",
        };
        Ok(as_text(&self.get(path, &[])?))
    }

    /// Zet het doel in de (eerste) target-container van de geladen sequence.
    /// `rotation` = positiehoek in graden (tegen de klok in vanaf noord, zoals NINA).
    pub fn set_sequence_target(
        &self,
        name: &str,
        ra_deg: f64,
        dec_deg: f64,
        index: u32,
        rotation: f64,
    ) -> Result<String, NinaError> {
        let rot = (rotation.rem_euclid(360.0) * 10.0).round() / 10.0;
        Ok(as_text(&self.get(
            "/sequence/set-target",
            &[
                ("name", name.to_string()),
                ("ra", ra_deg.to_string()),
                ("dec", dec_deg.to_string()),
                ("rotation", rot.to_string()),
                ("index", index.to_string()),
            ],
        )?))
    }

    /// Haal een beeld op (JPG). NINA stuurt bij een fout JSON met `Error`.
    fn image(
        &self,
        path: &str,
        params: &[(&str, String)],
        timeout_s: u64,
    ) -> Result<Vec<u8>, NinaError> {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(timeout_s)))
            .http_status_as_error(false)
            .build()
            .into();
        let mut req = agent.get(format!("{}{path}", self.base));
        for (k, v) in params {
            req = req.query(*k, v);
        }
        let mut resp = req.call().map_err(|e| {
            NinaError(tr!(
                "NINA niet bereikbaar op {a} ({e})",
                a = self.base,
                e = e
            ))
        })?;
        let status = resp.status().as_u16();
        let ctype = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let body = resp
            .body_mut()
            .with_config()
            .limit(200_000_000)
            .read_to_vec()
            .map_err(|e| NinaError(e.to_string()))?;
        if status != 200 || !ctype.starts_with("image/") {
            let err = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| v["Error"].as_str().map(String::from))
                .filter(|e| !e.is_empty());
            return Err(NinaError(
                err.unwrap_or_else(|| tr!("Geen beeld ontvangen van NINA").into()),
            ));
        }
        Ok(body)
    }

    /// Maak een opname (niet opslaan) en geef het beeld direct terug als JPG.
    pub fn capture_jpg(&self, seconds: f64, quality: u32) -> Result<Vec<u8>, NinaError> {
        self.image(
            "/equipment/camera/capture",
            &[
                ("duration", seconds.to_string()),
                ("save", "false".into()),
                ("waitForResult", "true".into()),
                ("stream", "true".into()),
                ("quality", quality.to_string()),
                ("imageType", "snapshot".into()),
            ],
            seconds.ceil() as u64 + 60,
        )
    }

    /// Beeldgeschiedenis van deze sessie (HFR, sterren, belichting per opname).
    pub fn image_history(&self) -> Result<Value, NinaError> {
        self.get("/image-history", &[("all", "true".into())])
    }

    /// Het laatste beeld zoals NINA het toont, als JPG.
    pub fn latest_image_jpg(&self, quality: u32) -> Result<Vec<u8>, NinaError> {
        self.image(
            "/prepared-image",
            &[("stream", "true".into()), ("quality", quality.to_string())],
            20,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    SequenceStart,
    SequenceStop,
    GuiderStart,
    GuiderStop,
    MountUnpark,
    MountPark,
}

impl Action {
    pub const ALL: [Action; 6] = [
        Action::SequenceStart,
        Action::SequenceStop,
        Action::GuiderStart,
        Action::GuiderStop,
        Action::MountUnpark,
        Action::MountPark,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Action::SequenceStart => tr!("Sequence starten"),
            Action::SequenceStop => tr!("Sequence stoppen"),
            Action::GuiderStart => tr!("Guiding starten"),
            Action::GuiderStop => tr!("Guiding stoppen"),
            Action::MountUnpark => tr!("Montering unparken"),
            Action::MountPark => tr!("Montering parkeren"),
        }
    }

    /// Eerst vragen of je het zeker weet.
    pub fn needs_confirm(self) -> bool {
        matches!(
            self,
            Action::SequenceStart | Action::SequenceStop | Action::MountPark
        )
    }
}

/// Regels voor de statuslijst: (onderdeel, tekst, ok).
pub fn describe(st: &NinaStatus) -> Vec<(String, String, bool)> {
    let mut rows = vec![(
        "NINA".to_string(),
        tr!("versie API {a}", a = st.version),
        true,
    )];
    let connected = |v: &Option<Value>| {
        v.as_ref()
            .is_some_and(|d| d["Connected"].as_bool().unwrap_or(false))
    };
    let s = |v: &Value, k: &str, d: &str| match &v[k] {
        Value::Null => d.to_string(),
        x => as_text(x),
    };

    if connected(&st.camera) {
        let c = st.camera.as_ref().unwrap();
        let extra = match c["Battery"].as_f64() {
            Some(b) if b >= 0.0 => tr!(", accu {b}%", b = b),
            _ => String::new(),
        };
        rows.push((
            tr!("Camera").into(),
            tr!(
                "{a} – {a2}, ISO {a3}{extra}",
                a = s(c, "Name", ""),
                a2 = s(c, "CameraState", ""),
                a3 = s(c, "Gain", "?"),
                extra = extra
            ),
            true,
        ));
    } else {
        rows.push((tr!("Camera").into(), tr!("niet verbonden").into(), false));
    }

    if connected(&st.mount) {
        let m = st.mount.as_ref().unwrap();
        let mut t = tr!(
            "{a} – RA {a2}, Dec {a3}, hoogte {a4}",
            a = s(m, "Name", ""),
            a2 = s(m, "RightAscensionString", "?"),
            a3 = s(m, "DeclinationString", "?"),
            a4 = s(m, "AltitudeString", "?")
        );
        if m["AtPark"].as_bool().unwrap_or(false) {
            t.push_str(tr!(" (geparkeerd)"));
        } else if m["TrackingEnabled"].as_bool().unwrap_or(false) {
            t.push_str(tr!(", volgt"));
        }
        if let Some(f) = m["TimeToMeridianFlipString"]
            .as_str()
            .filter(|f| !f.is_empty())
        {
            t.push_str(&tr!(", meridian flip over {f}", f = f));
        }
        rows.push((tr!("Montering").into(), t, true));
    } else {
        rows.push((tr!("Montering").into(), tr!("niet verbonden").into(), false));
    }

    if connected(&st.guider) {
        let g = st.guider.as_ref().unwrap();
        let mut t = s(g, "Name", "PHD2");
        match &g["RMSError"]["Total"]["Arcseconds"] {
            Value::Number(n) => t.push_str(&tr!(
                " – RMS {a}\"",
                a = format!("{:.2}", n.as_f64().unwrap_or(0.0))
            )),
            Value::Null => {}
            other => t.push_str(&tr!(" – RMS {a}\"", a = as_text(other))),
        }
        rows.push((tr!("Guiding").into(), t, true));
    } else {
        rows.push((tr!("Guiding").into(), tr!("niet verbonden").into(), false));
    }

    if connected(&st.focuser) {
        let f = st.focuser.as_ref().unwrap();
        rows.push((
            tr!("Focuser").into(),
            tr!(
                "{a} – positie {a2}",
                a = s(f, "Name", ""),
                a2 = s(f, "Position", "?")
            ),
            true,
        ));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn response_and_errors() {
        assert_eq!(
            unwrap_response(&json!({"Success": true, "Response": "2.1.0"}), 200).unwrap(),
            json!("2.1.0")
        );
        assert_eq!(
            unwrap_response(
                &json!({"Success": false, "Error": "Camera not connected"}),
                409
            )
            .unwrap_err()
            .0,
            "Camera not connected"
        );
        assert_eq!(
            unwrap_response(&json!({}), 500).unwrap_err().0,
            "NINA gaf fout 500"
        );
    }

    #[test]
    fn describe_like_python() {
        let st = NinaStatus {
            version: "2.2.1".into(),
            camera: Some(
                json!({"Connected": true, "Name": "Canon EOS 6D", "CameraState": "Idle", "Gain": 800, "Battery": 85}),
            ),
            mount: Some(
                json!({"Connected": true, "Name": "iOptron CEM25", "RightAscensionString": "05:35:17",
                               "DeclinationString": "-05° 23' 28\"", "AltitudeString": "31° 02'", "AtPark": false,
                               "TrackingEnabled": true, "TimeToMeridianFlipString": "01:12:00"}),
            ),
            guider: Some(
                json!({"Connected": true, "Name": "PHD2", "RMSError": {"Total": {"Arcseconds": 0.734}}}),
            ),
            focuser: None,
        };
        let rows = describe(&st);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1].1, "Canon EOS 6D – Idle, ISO 800, accu 85%");
        assert_eq!(rows[2].1, "iOptron CEM25 – RA 05:35:17, Dec -05° 23' 28\", hoogte 31° 02', volgt, meridian flip over 01:12:00");
        assert_eq!(rows[3].1, "PHD2 – RMS 0.73\"");
        let off = describe(&NinaStatus {
            version: "x".into(),
            ..Default::default()
        });
        assert_eq!(
            off[1],
            ("Camera".to_string(), "niet verbonden".to_string(), false)
        );
    }

    #[test]
    fn unreachable_gives_dutch_error() {
        let e = NinaClient::new("127.0.0.1", 9).version().unwrap_err();
        assert!(e.0.contains("NINA niet bereikbaar"), "{e}");
    }
}
