use std::{env, net::SocketAddr, path::PathBuf};

pub struct Config {
    pub bind: SocketAddr,
    pub data: PathBuf,
}

impl Config {
    pub fn load() -> Result<Self, std::net::AddrParseError> {
        Ok(Self {
            bind: env::var("PANFLIX_BIND")
                .unwrap_or_else(|_| "127.0.0.1:8080".into())
                .parse()?,
            data: env::var_os("PANFLIX_DATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| ".data".into()),
        })
    }
}
