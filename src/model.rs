use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sev {
    #[default]
    Info,
    Ok,
    Warn,
    Crit,
}

impl Sev {
    pub fn color(self) -> u32 {
        match self {
            Sev::Crit => 15548997,
            Sev::Warn => 16705372,
            Sev::Ok => 5763719,
            Sev::Info => 5793266,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Alert {
    #[serde(default)]
    pub sev: Sev,
    #[serde(default)]
    pub channel: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub batch: Option<String>,
    #[serde(default)]
    pub wave: u32,
    #[serde(default)]
    pub window: u64,
    #[serde(default)]
    pub cooldown: u64,
}

impl Alert {
    pub fn new(sev: Sev, channel: &str, title: impl Into<String>, body: impl Into<String>) -> Self {
        Alert {
            sev,
            channel: channel.to_string(),
            title: title.into(),
            body: body.into(),
            ..Default::default()
        }
    }

    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }

    pub fn cooldown(mut self, secs: u64) -> Self {
        self.cooldown = secs;
        self
    }

    pub fn batch(mut self, name: &str, window: u64, wave: u32) -> Self {
        self.batch = Some(name.to_string());
        self.window = window;
        self.wave = wave;
        self
    }
}
