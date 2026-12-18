use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

use crate::config::blip_dir;
use crate::constants::USER_AGENT_BROWSER;

const LIBRESPEED_SERVERS_URL: &str = "https://librespeed.org/backend-servers/servers.php";
const SERVERS_CACHE_TTL: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    Cloudflare,
    LibreSpeed,
    StaticHttp,
}

impl ProviderKind {
    pub fn label(self) -> &'static str {
        match self {
            ProviderKind::Cloudflare => "cloudflare",
            ProviderKind::LibreSpeed => "librespeed",
            ProviderKind::StaticHttp => "http",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerSpec {
    pub id: String,
    pub name: String,
    pub country: String,
    pub location: String,
    pub provider: ProviderKind,
    pub host: String,
    pub ping_url: String,
    pub down_url: String,
    pub up_url: String,
}

impl ServerSpec {
    pub fn cloudflare() -> Self {
        Self {
            id: "cloudflare".to_string(),
            name: "Cloudflare Anycast".to_string(),
            country: "AUTO".to_string(),
            location: "Nearest Edge (Anycast)".to_string(),
            provider: ProviderKind::Cloudflare,
            host: "speed.cloudflare.com".to_string(),
            ping_url: "https://speed.cloudflare.com/__down?bytes=0".to_string(),
            down_url: "https://speed.cloudflare.com/__down".to_string(),
            up_url: "https://speed.cloudflare.com/__up".to_string(),
        }
    }

    pub fn is_cloudflare(&self) -> bool {
        self.provider == ProviderKind::Cloudflare
    }

    pub fn edge_label(&self) -> String {
        if self.is_cloudflare() {
            "speed.cloudflare.com (Anycast)".to_string()
        } else {
            format!("{} ({})", self.host, self.country)
        }
    }

    pub fn colo_label(&self) -> String {
        if self.is_cloudflare() {
            "Detecting...".to_string()
        } else {
            format!("{} ({})", self.country, self.location)
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LibreSpeedRaw {
    id: Option<serde_json::Value>,
    name: Option<String>,
    server: Option<String>,
    #[serde(rename = "dlURL")]
    dl_url: Option<String>,
    #[serde(rename = "ulURL")]
    ul_url: Option<String>,
    #[serde(rename = "pingURL")]
    ping_url: Option<String>,
    country: Option<String>,
}

pub fn default_servers_cache_path() -> PathBuf {
    blip_dir().join("servers.json")
}

pub fn builtin_servers() -> Vec<ServerSpec> {
    let static_nodes = [
        (
            "hetzner-nbg1",
            "Hetzner Nuremberg",
            "DE",
            "Nuremberg, DE",
            "nbg1-speed.hetzner.com",
        ),
        (
            "hetzner-fsn1",
            "Hetzner Falkenstein",
            "DE",
            "Falkenstein, DE",
            "fsn1-speed.hetzner.com",
        ),
        (
            "hetzner-hel1",
            "Hetzner Helsinki",
            "FI",
            "Helsinki, FI",
            "hel1-speed.hetzner.com",
        ),
        (
            "hetzner-ash",
            "Hetzner Ashburn",
            "US",
            "Ashburn, VA, US",
            "ash-speed.hetzner.com",
        ),
        (
            "hetzner-hil",
            "Hetzner Hillsboro",
            "US",
            "Hillsboro, OR, US",
            "hil-speed.hetzner.com",
        ),
        (
            "hetzner-sin",
            "Hetzner Singapore",
            "SG",
            "Singapore, SG",
            "sin-speed.hetzner.com",
        ),
        (
            "ovh-rbx",
            "OVH Roubaix",
            "FR",
            "Roubaix, FR",
            "proof.ovh.net",
        ),
    ];

    let mut out = vec![ServerSpec::cloudflare()];
    for (id, name, country, location, host) in static_nodes {
        let bin_url = if host == "proof.ovh.net" {
            format!("https://{host}/files/100Mb.dat")
        } else {
            format!("https://{host}/100MB.bin")
        };
        out.push(ServerSpec {
            id: id.to_string(),
            name: name.to_string(),
            country: country.to_string(),
            location: location.to_string(),
            provider: ProviderKind::StaticHttp,
            host: host.to_string(),
            ping_url: bin_url.clone(),
            down_url: bin_url,
            up_url: "https://postman-echo.com/post".to_string(),
        });
    }
    out
}

pub fn parse_librespeed_json(raw: &str) -> Vec<ServerSpec> {
    let Ok(items) = serde_json::from_str::<Vec<LibreSpeedRaw>>(raw) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (idx, item) in items.into_iter().enumerate() {
        let Some(base_raw) = item.server else {
            continue;
        };
        let base = base_raw.trim();
        let base_https = if base.starts_with("//") {
            format!("https:{base}")
        } else if base.starts_with("http://") || base.starts_with("https://") {
            base.to_string()
        } else {
            format!("https://{base}")
        };
        if !base_https.starts_with("https://") {
            continue;
        }
        let base_trimmed = base_https.trim_end_matches('/');
        let host = base_trimmed
            .strip_prefix("https://")
            .unwrap_or(base_trimmed)
            .split('/')
            .next()
            .unwrap_or("librespeed")
            .to_string();

        let name = item
            .name
            .unwrap_or_else(|| host.clone())
            .trim()
            .to_string();
        let country = item
            .country
            .as_deref()
            .and_then(extract_country_code)
            .or_else(|| infer_country_from_name(&name))
            .unwrap_or_else(|| "INTL".to_string());

        let raw_id = match item.id {
            Some(serde_json::Value::Number(n)) => format!("ls-{n}"),
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => {
                format!("ls-{}", slugify(s.trim()))
            }
            _ => format!("ls-{}", idx + 1),
        };
        let dl_rel = item
            .dl_url
            .unwrap_or_else(|| "garbage.php".to_string())
            .trim_start_matches('/')
            .to_string();
        let ul_rel = item
            .ul_url
            .unwrap_or_else(|| "empty.php".to_string())
            .trim_start_matches('/')
            .to_string();
        let ping_rel = item
            .ping_url
            .unwrap_or_else(|| "empty.php".to_string())
            .trim_start_matches('/')
            .to_string();

        out.push(ServerSpec {
            id: raw_id,
            name: name.clone(),
            country,
            location: name,
            provider: ProviderKind::LibreSpeed,
            host,
            ping_url: format!("{base_trimmed}/{ping_rel}"),
            down_url: format!("{base_trimmed}/{dl_rel}"),
            up_url: format!("{base_trimmed}/{ul_rel}"),
        });
    }
    out
}

fn slugify(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn extract_country_code(raw: &str) -> Option<String> {
    let t = raw.trim().to_ascii_uppercase();
    if t.len() == 2 && t.chars().all(|c| c.is_ascii_alphabetic()) {
        return Some(t);
    }
    None
}

fn infer_country_from_name(name: &str) -> Option<String> {
    // Many LibreSpeed entries end with ", CC" or "(CC)" or "City, Country"
    if let Some((_, tail)) = name.rsplit_once(',') {
        let trimmed = tail.trim().trim_end_matches(')');
        if trimmed.len() == 2 && trimmed.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(trimmed.to_ascii_uppercase());
        }
    }
    if let Some(start) = name.rfind('(') {
        let inner = name[start + 1..].trim_end_matches(')').trim();
        if inner.len() == 2 && inner.chars().all(|c| c.is_ascii_alphabetic()) {
            return Some(inner.to_ascii_uppercase());
        }
    }
    let lower = name.to_ascii_lowercase();
    let mappings = [
        ("belgium", "BE"),
        ("brussels", "BE"),
        ("germany", "DE"),
        ("frankfurt", "DE"),
        ("nuremberg", "DE"),
        ("munich", "DE"),
        ("france", "FR"),
        ("paris", "FR"),
        ("netherlands", "NL"),
        ("amsterdam", "NL"),
        ("united kingdom", "GB"),
        ("london", "GB"),
        ("switzerland", "CH"),
        ("zurich", "CH"),
        ("finland", "FI"),
        ("helsinki", "FI"),
        ("sweden", "SE"),
        ("stockholm", "SE"),
        ("poland", "PL"),
        ("warsaw", "PL"),
        ("italy", "IT"),
        ("milan", "IT"),
        ("spain", "ES"),
        ("madrid", "ES"),
        ("united states", "US"),
        ("new york", "US"),
        ("chicago", "US"),
        ("dallas", "US"),
        ("los angeles", "US"),
        ("canada", "CA"),
        ("toronto", "CA"),
        ("brazil", "BR"),
        ("singapore", "SG"),
        ("japan", "JP"),
        ("tokyo", "JP"),
        ("india", "IN"),
        ("mumbai", "IN"),
        ("australia", "AU"),
        ("sydney", "AU"),
    ];
    for (kw, cc) in mappings {
        if lower.contains(kw) {
            return Some(cc.to_string());
        }
    }
    None
}

pub fn load_server_catalog(cache_path: &Path, allow_network: bool) -> Vec<ServerSpec> {
    let mut servers = builtin_servers();

    let cache_fresh = fs::metadata(cache_path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|mt| SystemTime::now().duration_since(mt).ok())
        .is_some_and(|age| age < SERVERS_CACHE_TTL);

    let cached_raw = if cache_path.exists() && (cache_fresh || !allow_network) {
        fs::read_to_string(cache_path).ok()
    } else if allow_network {
        if let Some(fetched) = fetch_librespeed_servers() {
            if let Some(parent) = cache_path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let tmp = cache_path.with_extension("tmp");
            if fs::write(&tmp, &fetched).is_ok() {
                let _ = fs::rename(&tmp, cache_path);
            }
            Some(fetched)
        } else {
            fs::read_to_string(cache_path).ok()
        }
    } else {
        None
    };

    if let Some(raw) = cached_raw {
        for srv in parse_librespeed_json(&raw) {
            if !servers.iter().any(|existing| existing.id == srv.id) {
                servers.push(srv);
            }
        }
    }

    servers
}

fn fetch_librespeed_servers() -> Option<String> {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(6))
        .build();
    let resp = agent
        .get(LIBRESPEED_SERVERS_URL)
        .set("User-Agent", USER_AGENT_BROWSER)
        .call()
        .ok()?;
    resp.into_string().ok()
}

pub fn filter_servers<'a>(catalog: &'a [ServerSpec], query: &str) -> Vec<&'a ServerSpec> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return catalog.iter().collect();
    }
    catalog
        .iter()
        .filter(|s| {
            s.id.to_ascii_lowercase().contains(&q)
                || s.name.to_ascii_lowercase().contains(&q)
                || s.country.to_ascii_lowercase().contains(&q)
                || s.location.to_ascii_lowercase().contains(&q)
                || s.host.to_ascii_lowercase().contains(&q)
        })
        .collect()
}

pub fn resolve_server(
    server_arg: Option<&str>,
    country_arg: Option<&str>,
    catalog: &[ServerSpec],
) -> Result<ServerSpec, String> {
    if let Some(raw) = server_arg {
        let q = raw.trim();
        if q.starts_with("https://") {
            let host = q
                .strip_prefix("https://")
                .unwrap_or(q)
                .split('/')
                .next()
                .unwrap_or("custom")
                .to_string();
            return Ok(ServerSpec {
                id: format!("custom-{}", slugify(&host)),
                name: format!("Custom ({host})"),
                country: country_arg
                    .map(|c| c.trim().to_ascii_uppercase())
                    .unwrap_or_else(|| "CUSTOM".to_string()),
                location: host.clone(),
                provider: ProviderKind::StaticHttp,
                host,
                ping_url: q.to_string(),
                down_url: q.to_string(),
                up_url: "https://postman-echo.com/post".to_string(),
            });
        }
        let q_lower = q.to_ascii_lowercase();
        if let Some(exact) = catalog
            .iter()
            .find(|s| s.id.to_ascii_lowercase() == q_lower)
        {
            return Ok(exact.clone());
        }
        if let Some(partial) = catalog.iter().find(|s| {
            s.name.to_ascii_lowercase().contains(&q_lower)
                || s.host.to_ascii_lowercase().contains(&q_lower)
        }) {
            return Ok(partial.clone());
        }
        return Err(format!(
            "unknown server '{q}' (run `blip --list-servers` to see available servers)"
        ));
    }

    if let Some(cc) = country_arg {
        let cc_upper = cc.trim().to_ascii_uppercase();
        if let Some(matched) = catalog
            .iter()
            .find(|s| s.country.eq_ignore_ascii_case(&cc_upper))
        {
            return Ok(matched.clone());
        }
        return Err(format!(
            "no server found for country '{cc_upper}' (run `blip --list-servers` to see available countries)"
        ));
    }

    Ok(ServerSpec::cloudflare())
}
