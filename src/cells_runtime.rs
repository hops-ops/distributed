//! Cells HTTP origin shared by celld and workerd.
//!
//! Durable cells speak the same wait-path over HTTP whichever Workers host
//! serves the Wrangler project. `CELLS_URL` is the runtime-neutral origin;
//! `CELLD_URL` and `WORKERD_URL` remain accepted aliases so existing celld
//! deployments keep working.

/// Runtime-neutral cells origin.
pub const CELLS_URL_ENV: &str = "CELLS_URL";
/// Historical celld origin. Still read when `CELLS_URL` is unset.
pub const CELLD_URL_ENV: &str = "CELLD_URL";
/// workerd origin. Read when `CELLS_URL` and `CELLD_URL` are unset.
pub const WORKERD_URL_ENV: &str = "WORKERD_URL";
/// `celld` (default) or `workerd`. Selects the local serve binary.
pub const CELLS_RUNTIME_ENV: &str = "CELLS_RUNTIME";

/// Which Workers host is serving the cells project.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CellsRuntime {
    /// denoland celld (`celld dev` / CelldStack).
    Celld,
    /// Cloudflare workerd (`workerd serve` / WorkerdStack).
    Workerd,
}

impl CellsRuntime {
    /// Parse `CELLS_RUNTIME`. Empty or unset is [`Self::Celld`].
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "" | "celld" => Ok(Self::Celld),
            "workerd" => Ok(Self::Workerd),
            other => Err(format!(
                "{CELLS_RUNTIME_ENV} must be celld or workerd, not {other}"
            )),
        }
    }

    /// Health paths a live probe should try, in order.
    pub fn health_paths(self) -> &'static [&'static str] {
        match self {
            Self::Celld => &[
                "/health",
                "/__celld/health",
                "/.well-known/celld/health",
                "/",
            ],
            Self::Workerd => &["/health", "/"],
        }
    }
}

/// `CELLS_RUNTIME` from the environment, defaulting to celld.
pub fn cells_runtime_from_env() -> Result<CellsRuntime, String> {
    CellsRuntime::parse(&std::env::var(CELLS_RUNTIME_ENV).unwrap_or_default())
}

/// Cells HTTP origin: `CELLS_URL`, else `CELLD_URL`, else `WORKERD_URL`.
pub fn cells_origin_from_env() -> Result<String, String> {
    for name in [CELLS_URL_ENV, CELLD_URL_ENV, WORKERD_URL_ENV] {
        if let Ok(value) = std::env::var(name) {
            let value = value.trim().trim_end_matches('/').to_string();
            if value.is_empty() {
                continue;
            }
            if !(value.starts_with("http://") || value.starts_with("https://")) {
                return Err(format!("{name} must be http(s): {value}"));
            }
            return Ok(value);
        }
    }
    Err(format!(
        "{CELLS_URL_ENV}, {CELLD_URL_ENV}, or {WORKERD_URL_ENV} is required"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_parse_defaults_to_celld() {
        assert_eq!(CellsRuntime::parse("").unwrap(), CellsRuntime::Celld);
        assert_eq!(CellsRuntime::parse("celld").unwrap(), CellsRuntime::Celld);
        assert_eq!(
            CellsRuntime::parse("workerd").unwrap(),
            CellsRuntime::Workerd
        );
        assert!(CellsRuntime::parse("miniflare").is_err());
    }

    #[test]
    fn workerd_health_skips_celld_operator_paths() {
        assert!(CellsRuntime::Workerd
            .health_paths()
            .iter()
            .all(|path| !path.contains("celld")));
        assert!(CellsRuntime::Celld
            .health_paths()
            .contains(&"/.well-known/celld/health"));
    }
}
