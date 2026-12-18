use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Values that can only change with a restart. Everything else lives in the database.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub data_dir: PathBuf,
    /// Address every service listens on. 127.0.0.1 = this PC only, 0.0.0.0 = public.
    pub bind: String,
    pub panel_port: u16,
    pub panel_tls: bool,
    pub http_port: u16,
    pub https_port: u16,
    pub ftp_port: u16,
    pub ftp_passive_from: u16,
    pub ftp_passive_to: u16,
    pub dns_port: u16,
    pub smtp_port: u16,
    /// Sending mail from mail programs: 587 (STARTTLS) and 465 (TLS). 0 turns a port off.
    pub submission_port: u16,
    pub smtps_port: u16,
    pub pop3_port: u16,
    pub pop3s_port: u16,
    pub imap_port: u16,
    pub imaps_port: u16,
    pub mysql_port: u16,
    pub pma_port: u16,
    /// Roundcube webmail, if it is installed.
    pub webmail_port: u16,
    pub php_workers_per_site: usize,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            data_dir: "data".into(),
            bind: "127.0.0.1".into(),
            panel_port: 8880,
            panel_tls: false,
            http_port: 80,
            https_port: 443,
            ftp_port: 21,
            ftp_passive_from: 50000,
            ftp_passive_to: 50100,
            dns_port: 53,
            smtp_port: 25,
            submission_port: 587,
            smtps_port: 465,
            pop3_port: 110,
            pop3s_port: 995,
            imap_port: 143,
            imaps_port: 993,
            mysql_port: 3306,
            pma_port: 8881,
            webmail_port: 8882,
            php_workers_per_site: 4,
        }
    }
}

impl Config {
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let mut c = if path.exists() {
            toml::from_str::<Config>(&std::fs::read_to_string(path)?)?
        } else {
            let c = Config::default();
            let head = "# SORA PANEL configuration. Restart the panel after editing.\n# bind = \"127.0.0.1\" keeps everything on this computer; use \"0.0.0.0\" to serve the network.\n# Turn panel_tls on before exposing the panel.\n\n";
            std::fs::write(path, format!("{head}{}", toml::to_string(&c)?))?;
            c
        };
        c.bind.parse::<std::net::IpAddr>().map_err(|_| anyhow::anyhow!("config: bind must be an IP address"))?;
        if c.data_dir.is_relative() {
            let base = path.parent().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_path_buf()).unwrap_or(std::env::current_dir()?);
            c.data_dir = base.join(&c.data_dir);
        }
        std::fs::create_dir_all(&c.data_dir)?;
        c.data_dir = crate::paths::plain(&c.data_dir.canonicalize()?);
        Ok(c)
    }
    pub fn home(&self, username: &str) -> PathBuf {
        self.data_dir.join("homes").join(username)
    }
    pub fn runtime(&self) -> PathBuf {
        self.data_dir.join("runtime")
    }
    pub fn logs(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
}
