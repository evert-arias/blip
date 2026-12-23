use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

pub const VERSION: &str = match option_env!("BLIP_BUILD_VERSION") {
    Some(v) => {
        if v.is_empty() {
            env!("CARGO_PKG_VERSION")
        } else {
            v
        }
    }
    None => env!("CARGO_PKG_VERSION"),
};

pub const UNICODE_LOGO_DOTS: [&str; 4] = ["·", "▪", "■", "▪"];
pub const ASCII_LOGO_DOTS: [&str; 4] = ["*", "o", "O", "o"];

pub const UNICODE_PULSE_BARS: [[&str; 3]; 4] = [
    ["  ▁", " ▃▅", "▂▆█"],
    [" ▁ ", "▃▅▂", "▆█▄"],
    ["▁  ", "▅▂▄", "█▄▆"],
    [" ▁ ", "▂▄▆", "▄▆█"],
];

pub const ASCII_PULSE_BARS: [[&str; 3]; 4] = [
    ["  #", " ##", "###"],
    [" # ", "## ", "###"],
    ["#  ", "# #", "###"],
    [" # ", " ##", "###"],
];

pub const H_EIGHTHS: [&str; 9] = [" ", "▏", "▎", "▍", "▌", "▋", "▊", "▉", "█"];
pub const ASCII_SPARK_BARS: [&str; 8] = [".", ":", "-", "=", "+", "*", "#", "@"];

const BRAILLE_LEFT: [u32; 5] = [0x00, 0x40, 0x44, 0x46, 0x47];
const BRAILLE_RIGHT: [u32; 5] = [0x00, 0x80, 0xA0, 0xB0, 0xB8];

pub const LOGO_UNICODE: [&str; 5] = [
    "██╗     ██╗ {dot}        ",
    "██║     ██║██╗██████╗ ",
    "██████╗ ██║██║██╔══██╗",
    "██████╔╝██║██║██████╔╝",
    "╚═════╝ ╚═╝╚═╝██╔═══╝ ",
];

pub const LOGO_ASCII: [&str; 5] = [
    " _     _ _      {dot}",
    "| |__ | (_)_ __   ",
    "| '_ \\| | | '_ \\  ",
    "| |_) | | | |_) | ",
    "|_.__/|_|_| .__/  ",
];

static USE_UNICODE: AtomicBool = AtomicBool::new(true);
static USE_NERD_FONT: AtomicBool = AtomicBool::new(false);

pub fn use_unicode() -> bool {
    USE_UNICODE.load(Ordering::Relaxed)
}

pub fn set_unicode(enabled: bool) {
    USE_UNICODE.store(enabled, Ordering::Relaxed);
}

pub fn use_nerd_font() -> bool {
    USE_NERD_FONT.load(Ordering::Relaxed)
}

pub fn set_nerd_font(enabled: bool) {
    USE_NERD_FONT.store(enabled, Ordering::Relaxed);
}

pub fn cycle_glyph_mode() -> &'static str {
    match (use_unicode(), use_nerd_font()) {
        (true, false) => {
            set_unicode(true);
            set_nerd_font(true);
            "nerd"
        }
        (true, true) => {
            set_unicode(false);
            set_nerd_font(false);
            "ascii"
        }
        _ => {
            set_unicode(true);
            set_nerd_font(false);
            "unicode"
        }
    }
}

pub fn logo_dots() -> &'static [&'static str; 4] {
    if use_unicode() {
        &UNICODE_LOGO_DOTS
    } else {
        &ASCII_LOGO_DOTS
    }
}

pub fn pulse_bars() -> &'static [[&'static str; 3]; 4] {
    if use_unicode() {
        &UNICODE_PULSE_BARS
    } else {
        &ASCII_PULSE_BARS
    }
}

/// Returns the 3-cell glyphs and the index (`0..3`) of the highlighted cell for a
/// calm status-line pulse wave paced at ~320 ms per frame (`80 ms` tick × 4).
/// `phase_key` is one of `"ping"`, `"download"`, `"upload"`, `"detecting"`, or `"cancelling"`.
pub fn status_pulse_wave_for(
    phase_key: &str,
    tick: usize,
    unicode: bool,
) -> ([&'static str; 3], usize) {
    let step = tick / 4;
    if unicode {
        match phase_key {
            "download" => (["↓", "↓", "↓"], step % 3),
            "upload" => (["↑", "↑", "↑"], 2 - (step % 3)),
            _ => (["●", "●", "●"], [0, 1, 2, 1][step % 4]),
        }
    } else {
        match phase_key {
            "download" => (["v", "v", "v"], step % 3),
            "upload" => (["^", "^", "^"], 2 - (step % 3)),
            _ => (["*", "*", "*"], [0, 1, 2, 1][step % 4]),
        }
    }
}

pub fn status_pulse_wave(phase_key: &str, tick: usize) -> ([&'static str; 3], usize) {
    status_pulse_wave_for(phase_key, tick, use_unicode())
}

/// Split a trailing `"..."` from a loading status message and return an animated
/// `.` / `..` / `...` suffix paced at ~480 ms per step (`80 ms` tick × 6).
pub fn animate_ellipsis(text: &str, tick: usize) -> (&str, &'static str) {
    if let Some(base) = text.strip_suffix("...") {
        let dots = [".", "..", "..."][(tick / 6) % 3];
        (base, dots)
    } else {
        (text, "")
    }
}

pub const MASK_VISUAL: &str = "░░░░░░░░░░░░";
pub const MASK_VISUAL_ASN: &str = "░░░░░░░░░░░░ (AS░░░░░)";
pub const MASK_VISUAL_IP: &str = "░░░.░░░.░░░.░░░";
pub const MASK_VISUAL_SHORT: &str = "░░░";
pub const MASK_VISUAL_EDGE: &str = "░░░ (░░░░░░░░░░)";
pub const MASK_ASCII: &str = "******";

pub fn to_ascii(text: &str) -> String {
    if use_unicode() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '╭' | '╮' | '╰' | '╯' | '╔' | '╗' | '╚' | '╝' => out.push('+'),
            '─' | '—' => out.push('-'),
            '░' => out.push('*'),
            '│' | '║' | '•' => out.push('|'),
            '═' => out.push('='),
            '·' | '▁' => out.push('.'),
            '▪' | '◉' => out.push('o'),
            '■' => out.push('O'),
            '█' | '▏' | '▎' | '▍' | '▌' | '▋' | '▊' | '▉' | '▇' => out.push('#'),
            '▂' => out.push(':'),
            '▃' => out.push('-'),
            '▄' => out.push('='),
            '▅' => out.push('+'),
            '▆' | '●' => out.push('*'),
            '↑' | '▲' => out.push('^'),
            '↓' => out.push('v'),
            '←' => out.push('<'),
            '→' | '▸' => out.push('>'),
            '✖' => out.push('x'),
            '★' => out.push('*'),
            '♥' => out.push_str("<3"),
            '🔒' => out.push_str("[LOCK]"),
            '🎨' => out.push_str("[THEME]"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn glyph(name: &str) -> &'static str {
    if use_unicode() && use_nerd_font() {
        match name {
            "heart" => "\u{f004}",   // nf-fa-heart
            "lock" => "\u{f033e}",   // nf-md-lock
            "theme" => "\u{f03d8}",  // nf-md-palette
            _ => "",
        }
    } else if use_unicode() {
        match name {
            "heart" => "♥",
            "lock" => "🔒",
            "theme" => "🎨",
            _ => "",
        }
    } else {
        match name {
            "heart" => "<3",
            "lock" => "[LOCK]",
            "theme" => "[THEME]",
            _ => "",
        }
    }
}

pub fn build_logo_lines(dot: &str) -> Vec<String> {
    let template = if use_unicode() {
        &LOGO_UNICODE
    } else {
        &LOGO_ASCII
    };
    let rendered_dot = if use_unicode() {
        dot.to_string()
    } else {
        to_ascii(dot)
    };
    template
        .iter()
        .map(|line| line.replace("{dot}", &rendered_dot))
        .collect()
}

pub fn terminal_supports_unicode() -> bool {
    !std::env::var("TERM")
        .unwrap_or_default()
        .trim()
        .eq_ignore_ascii_case("dumb")
}

#[derive(Debug, Clone, Copy)]
pub struct SizePreset {
    pub label: &'static str,
    pub short_label: &'static str,
    pub duration_secs: u64,
    pub down_bytes: u64,
    pub up_bytes: u64,
    pub compat_mb: u32,
}

pub const SIZE_PRESETS: [SizePreset; 3] = [
    SizePreset {
        label: "Quick (4s)",
        short_label: "4s",
        duration_secs: 4,
        down_bytes: 500_000_000,
        up_bytes: 250_000_000,
        compat_mb: 25,
    },
    SizePreset {
        label: "Standard (8s)",
        short_label: "8s",
        duration_secs: 8,
        down_bytes: 1_000_000_000,
        up_bytes: 500_000_000,
        compat_mb: 50,
    },
    SizePreset {
        label: "Extended (12s)",
        short_label: "12s",
        duration_secs: 12,
        down_bytes: 2_000_000_000,
        up_bytes: 1_000_000_000,
        compat_mb: 100,
    },
];

pub fn size_preset_for_mb(mb: u32) -> usize {
    match mb {
        50 => 1,
        100 => 2,
        _ => 0,
    }
}

pub const VPN_PREFIXES: [&str; 11] = [
    "utun",
    "tun",
    "tap",
    "wg",
    "tailscale",
    "ppp",
    "ipsec",
    "zt",
    "nordlynx",
    "proton",
    "mullvad",
];

pub const USER_AGENT_BROWSER: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub fn iata_city(code: &str) -> Option<&'static str> {
    match code {
        // India
        "AMD" => Some("Ahmedabad, IN"),
        "BBI" => Some("Bhubaneswar, IN"),
        "BLR" => Some("Bengaluru, IN"),
        "BOM" => Some("Mumbai, IN"),
        "CCU" => Some("Kolkata, IN"),
        "COK" => Some("Kochi, IN"),
        "DEL" => Some("New Delhi, IN"),
        "GAU" => Some("Guwahati, IN"),
        "HYD" => Some("Hyderabad, IN"),
        "IXC" => Some("Chandigarh, IN"),
        "JAI" => Some("Jaipur, IN"),
        "LKO" => Some("Lucknow, IN"),
        "MAA" => Some("Chennai, IN"),
        "NAG" => Some("Nagpur, IN"),
        "PAT" => Some("Patna, IN"),
        "PNQ" => Some("Pune, IN"),
        "VTZ" => Some("Visakhapatnam, IN"),
        // Asia-Pacific & Middle East
        "BKK" => Some("Bangkok, TH"),
        "CGK" => Some("Jakarta, ID"),
        "DOH" => Some("Doha, QA"),
        "DXB" => Some("Dubai, AE"),
        "HKG" => Some("Hong Kong, HK"),
        "ICN" => Some("Seoul, KR"),
        "KUL" => Some("Kuala Lumpur, MY"),
        "MNL" => Some("Manila, PH"),
        "NRT" => Some("Tokyo, JP"),
        "SIN" => Some("Singapore, SG"),
        "SYD" => Some("Sydney, AU"),
        "TPE" => Some("Taipei, TW"),
        // Europe
        "AMS" => Some("Amsterdam, NL"),
        "ARN" => Some("Stockholm, SE"),
        "CDG" => Some("Paris, FR"),
        "DUB" => Some("Dublin, IE"),
        "FRA" => Some("Frankfurt, DE"),
        "LHR" => Some("London, GB"),
        "MAD" => Some("Madrid, ES"),
        "MRS" => Some("Marseille, FR"),
        "MXP" => Some("Milan, IT"),
        "WAW" => Some("Warsaw, PL"),
        "ZRH" => Some("Zurich, CH"),
        // Americas & Africa
        "ATL" => Some("Atlanta, US"),
        "DFW" => Some("Dallas, US"),
        "EWR" => Some("Newark, US"),
        "GRU" => Some("São Paulo, BR"),
        "IAD" => Some("Ashburn, US"),
        "JNB" => Some("Johannesburg, ZA"),
        "LAX" => Some("Los Angeles, US"),
        "MIA" => Some("Miami, US"),
        "ORD" => Some("Chicago, US"),
        "SEA" => Some("Seattle, US"),
        "SJC" => Some("San Jose, US"),
        "YYZ" => Some("Toronto, CA"),
        _ => None,
    }
}

pub fn parse_colo_info(colo_raw: Option<&serde_json::Value>) -> (String, String) {
    let Some(val) = colo_raw else {
        return ("--".to_string(), "Detecting...".to_string());
    };
    if val.is_null() {
        return ("--".to_string(), "Detecting...".to_string());
    }

    let mut map_data: Option<HashMap<String, serde_json::Value>> = None;
    if let Some(obj) = val.as_object() {
        map_data = Some(obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
    } else if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() || matches!(trimmed, "--" | "None" | "null") {
            return ("--".to_string(), "Detecting...".to_string());
        }
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
                if let Some(obj) = parsed.as_object() {
                    map_data = Some(obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
                }
            } else {
                // Handle single-quoted Python dict strings if present in legacy DB rows
                let jsonish = trimmed.replace('\'', "\"");
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&jsonish) {
                    if let Some(obj) = parsed.as_object() {
                        map_data = Some(obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
                    }
                }
            }
        }
    }

    if let Some(data) = map_data {
        let iata = data
            .get("iata")
            .or_else(|| data.get("code"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_uppercase();
        let city = data
            .get("city")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let cca2 = data
            .get("cca2")
            .or_else(|| data.get("country"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_uppercase();
        if !iata.is_empty() {
            if !city.is_empty() && !cca2.is_empty() {
                return (iata.clone(), format!("{iata} ({city}, {cca2})"));
            }
            if !city.is_empty() {
                return (iata.clone(), format!("{iata} ({city})"));
            }
            if let Some(mapped) = iata_city(&iata) {
                return (iata.clone(), format!("{iata} ({mapped})"));
            }
            return (iata.clone(), iata);
        }
    }

    let code = match val.as_str() {
        Some(s) => s.trim().to_string(),
        None => val.to_string(),
    };
    let upper = code.to_uppercase();
    if upper == "FALLBACK" {
        return ("Fallback".to_string(), "Fallback (ipinfo.io)".to_string());
    }
    if upper == "HETZNER" {
        return ("HETZNER".to_string(), "NBG1 (Nuremberg, DE)".to_string());
    }
    if upper.len() > 4 && upper.as_bytes()[3] == b' ' && code.contains('(') {
        return (upper[..3].to_string(), code);
    }
    if let Some(mapped) = iata_city(&upper) {
        return (upper.clone(), format!("{upper} ({mapped})"));
    }
    (upper, code)
}

pub fn parse_colo_str(raw: &str) -> (String, String) {
    parse_colo_info(Some(&serde_json::Value::String(raw.to_string())))
}

pub fn format_edge_node(raw: &str, privacy: bool) -> String {
    if privacy {
        return "░░░ (░░░░░░░░░░)".to_string();
    }
    let (_, display) = parse_colo_str(raw);
    display
}

fn braille_level(val: Option<f64>, scale: f64, floor: f64) -> usize {
    let Some(v) = val else {
        return 0;
    };
    if v <= 0.0 {
        return 0;
    }
    if floor > 0.0 && scale > floor {
        let ratio = ((v - floor) / (scale - floor)).clamp(0.0, 1.0);
        return 1 + ((ratio * 3.0).round() as usize).min(3);
    }
    (((v / scale) * 4.0).round() as usize).clamp(1, 4)
}

pub fn render_sparkline(vals: &[f64], peak: Option<f64>, floor: f64) -> String {
    render_sparkline_inner(vals, peak, floor, false)
}

pub fn render_sparkline_live(vals: &[f64], peak: Option<f64>, floor: f64) -> String {
    render_sparkline_inner(vals, peak, floor, true)
}

fn render_sparkline_inner(
    vals: &[f64],
    peak: Option<f64>,
    floor: f64,
    pad_end: bool,
) -> String {
    if vals.is_empty() {
        return String::new();
    }
    let max_val = vals.iter().copied().fold(0.0_f64, f64::max);
    let mut scale = peak.filter(|&p| p > 0.0).unwrap_or(max_val);
    if scale <= 0.0 {
        scale = 1.0;
    }

    if !use_unicode() {
        let mut out = String::with_capacity(vals.len());
        for &v in vals {
            let idx = if floor > 0.0 && scale > floor {
                (((v - floor) / (scale - floor)) * 7.0).round() as isize
            } else {
                ((v / scale) * 7.0).round() as isize
            };
            let idx = idx.clamp(0, 7) as usize;
            out.push_str(ASCII_SPARK_BARS[idx]);
        }
        return out;
    }

    let mut padded: Vec<Option<f64>> = Vec::with_capacity(vals.len() + 1);
    if !pad_end && vals.len() % 2 == 1 {
        padded.push(None);
    }
    for &v in vals {
        padded.push(Some(v));
    }
    if pad_end && vals.len() % 2 == 1 {
        padded.push(None);
    }

    let mut out = String::with_capacity(padded.len() / 2);
    for &[c0, c1] in padded.as_chunks::<2>().0 {
        let left = BRAILLE_LEFT[braille_level(c0, scale, floor)];
        let right = BRAILLE_RIGHT[braille_level(c1, scale, floor)];
        if let Some(ch) = char::from_u32(0x2800 | left | right) {
            out.push(ch);
        }
    }
    out
}

pub fn render_thick_bar(width: usize, progress: f64) -> String {
    let clamped = progress.clamp(0.0, 1.0);
    if !use_unicode() {
        let filled = ((width as f64) * clamped).round().clamp(0.0, width as f64) as usize;
        return format!("{}{}", "#".repeat(filled), "-".repeat(width - filled));
    }
    let total_eighths = ((width as f64) * 8.0 * clamped).round() as usize;
    let full_cells = total_eighths / 8;
    let rem_eighths = total_eighths % 8;

    if full_cells >= width {
        return "█".repeat(width);
    }
    let partial = if rem_eighths > 0 {
        H_EIGHTHS[rem_eighths]
    } else {
        ""
    };
    let empty_cells = width
        .saturating_sub(full_cells)
        .saturating_sub(if partial.is_empty() { 0 } else { 1 });
    format!(
        "{}{}{}",
        "█".repeat(full_cells),
        partial,
        "░".repeat(empty_cells)
    )
}

pub fn split_legacy_iface_vpn(raw_iface: &str, raw_vpn: &str) -> (String, String) {
    let iface_s = if raw_iface.is_empty() {
        "Unknown"
    } else {
        raw_iface
    };
    let vpn_s = raw_vpn.trim();
    if vpn_s.is_empty() && iface_s.contains(" + VPN(") && iface_s.ends_with(')') {
        if let Some((base, tail)) = iface_s.split_once(" + VPN(") {
            return (
                base.trim().to_string(),
                tail.trim_end_matches(')').trim().to_string(),
            );
        }
    }
    (iface_s.to_string(), vpn_s.to_string())
}

pub fn iface_media_type(iface: &str) -> String {
    if let Some((prefix, _)) = iface.split_once('(') {
        prefix.trim().to_string()
    } else {
        String::new()
    }
}

pub fn mask_iface(iface: &str) -> String {
    if let Some((prefix, _)) = iface.split_once('(') {
        format!("{} ({MASK_VISUAL_SHORT})", prefix.trim())
    } else {
        MASK_VISUAL_SHORT.to_string()
    }
}

pub fn mask_iface_ascii(iface: &str) -> String {
    if let Some((prefix, _)) = iface.split_once('(') {
        format!("{} ({MASK_ASCII})", prefix.trim())
    } else {
        MASK_ASCII.to_string()
    }
}

/// Strip ANSI/VT100 CSI, OSC, DCS/SOS/PM/APC, 2-byte ESC sequences, C0/C1 control
/// characters, and Unicode BiDi override/isolate controls from untrusted external strings
/// before printing or storing them. Preserves normal UTF-8 text and (when `allow_newlines`
/// is true) LF newlines.
pub fn strip_terminal_escapes(input: &str, allow_newlines: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    // CSI: ESC [ <params/intermediates 0x20..=0x3F>* <final 0x40..=0x7E>
                    chars.next();
                    for nc in chars.by_ref() {
                        if ('@'..='~').contains(&nc) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    // OSC: ESC ] ... (BEL | ESC \ | 0x9C)
                    chars.next();
                    while let Some(nc) = chars.next() {
                        if nc == '\x07' || nc == '\u{009C}' {
                            break;
                        }
                        if nc == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some('P' | 'X' | '^' | '_') => {
                    // DCS / SOS / PM / APC string: ESC <intro> ... (ESC \ | 0x9C)
                    chars.next();
                    while let Some(nc) = chars.next() {
                        if nc == '\u{009C}' {
                            break;
                        }
                        if nc == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(nc) if (' '..='/').contains(&nc) => {
                    // Intermediate bytes followed by one final byte (e.g. ESC ( B)
                    chars.next();
                    for ic in chars.by_ref() {
                        if ('0'..='~').contains(&ic) {
                            break;
                        }
                    }
                }
                Some(nc) if ('0'..='~').contains(&nc) => {
                    // Two-byte escape sequence (e.g. ESC c reset)
                    chars.next();
                }
                _ => {}
            },
            '\u{009B}' => {
                // 8-bit C1 CSI
                for nc in chars.by_ref() {
                    if ('@'..='~').contains(&nc) {
                        break;
                    }
                }
            }
            '\u{009D}' | '\u{0090}' | '\u{0098}' | '\u{009E}' | '\u{009F}' => {
                // 8-bit C1 OSC / DCS / SOS / PM / APC
                while let Some(nc) = chars.next() {
                    if nc == '\x07' || nc == '\u{009C}' {
                        break;
                    }
                    if nc == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            // Unicode BiDi override/isolate controls that can spoof displayed text direction
            '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}' => {}
            '\n' => {
                if allow_newlines {
                    out.push('\n');
                } else {
                    out.push(' ');
                }
            }
            '\t' => {
                if allow_newlines {
                    out.push_str("  ");
                } else {
                    out.push(' ');
                }
            }
            ch if ch.is_control() => {}
            ch => out.push(ch),
        }
    }
    out
}

/// Read at most `max_bytes` UTF-8 bytes from `reader`, returning `None` if the stream
/// exceeds `max_bytes`, fails I/O, or is not valid UTF-8.
pub fn read_bounded_string<R: std::io::Read>(reader: R, max_bytes: usize) -> Option<String> {
    use std::io::Read;
    let limit = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::new();
    reader.take(limit).read_to_end(&mut buf).ok()?;
    if buf.len() > max_bytes {
        return None;
    }
    String::from_utf8(buf).ok()
}

