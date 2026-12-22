use std::io::Read;
use std::net::UdpSocket;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::bufferbloat::{
    compute_blip_score, compute_loaded_stats, diagnose_bufferbloat, GatewayReport,
    LoadedLatencyStats,
};
use crate::constants::{parse_colo_info, USER_AGENT_BROWSER, VPN_PREFIXES};
use crate::servers::{ProviderKind, ServerSpec};

#[derive(Debug, Clone, Copy)]
pub struct TestOptions {
    pub duration_secs: u64,
    pub streams: Option<usize>,
    pub max_down_bytes: u64,
    pub max_up_bytes: u64,
    pub bufferbloat_mode: bool,
}

impl Default for TestOptions {
    fn default() -> Self {
        Self {
            duration_secs: 8,
            streams: None,
            max_down_bytes: 1_000_000_000,
            max_up_bytes: 500_000_000,
            bufferbloat_mode: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestPhase {
    Idle,
    Ping,
    Download,
    Upload,
    Done,
    Error,
}

impl TestPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            TestPhase::Idle => "idle",
            TestPhase::Ping => "ping",
            TestPhase::Download => "download",
            TestPhase::Upload => "upload",
            TestPhase::Done => "done",
            TestPhase::Error => "error",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RunnerState {
    pub phase: TestPhase,
    pub progress: f64,
    pub status: String,
    pub ping_val: String,
    pub jitter_val: String,
    pub loss_val: String,
    pub loss_source: String,
    pub down_latency_val: String,
    pub up_latency_val: String,
    pub down_val: String,
    pub up_val: String,
    pub live_down_samples: Vec<f64>,
    pub live_up_samples: Vec<f64>,

    pub isp: String,
    pub asn: String,
    pub location: String,
    pub ip: String,
    pub colo_code: String,
    pub colo_display: String,
    pub edge_server: String,
    pub tls_version: String,
    pub iface_summary: String,
    pub iface_type: String,
    pub vpn_name: String,
    pub lan_ip: String,
}

impl Default for RunnerState {
    fn default() -> Self {
        Self {
            phase: TestPhase::Idle,
            progress: 0.0,
            status: "Ready — Press [r] to run speed test".to_string(),
            ping_val: "--".to_string(),
            jitter_val: "--".to_string(),
            loss_val: "--".to_string(),
            loss_source: String::new(),
            down_latency_val: "--".to_string(),
            up_latency_val: "--".to_string(),
            down_val: "--".to_string(),
            up_val: "--".to_string(),
            live_down_samples: Vec::new(),
            live_up_samples: Vec::new(),
            isp: "Detecting ISP...".to_string(),
            asn: String::new(),
            location: "Detecting location...".to_string(),
            ip: "...".to_string(),
            colo_code: "--".to_string(),
            colo_display: "Detecting...".to_string(),
            edge_server: "speed.cloudflare.com (Anycast)".to_string(),
            tls_version: "TLS 1.3".to_string(),
            iface_summary: "Detecting...".to_string(),
            iface_type: "Unknown".to_string(),
            vpn_name: String::new(),
            lan_ip: "...".to_string(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct PhaseTimings {
    pub ping_http_ms: u64,
    pub icmp_ms: u64,
    pub down_ms: u64,
    pub up_ms: u64,
}

#[derive(Debug, Clone)]
pub struct TestResult {
    pub ping_ms: f64,
    pub down_mbps: f64,
    pub up_mbps: f64,
    pub actual_down_mb: f64,
    pub actual_up_mb: f64,
    pub jitter_ms: Option<f64>,
    pub packet_loss_pct: Option<f64>,
    pub ping_min_ms: Option<f64>,
    pub ping_max_ms: Option<f64>,
    pub loss_source: Option<String>,
    pub down_latency_ms: Option<f64>,
    pub up_latency_ms: Option<f64>,
    pub down_latency_stats: Option<LoadedLatencyStats>,
    pub up_latency_stats: Option<LoadedLatencyStats>,
    pub gateway: Option<GatewayReport>,
    pub down_streams: Option<usize>,
    pub up_streams: Option<usize>,
    pub timings: PhaseTimings,
}

#[derive(Debug)]
pub enum TestError {
    Cancelled,
    Permission(String),
    Other(String),
}

impl std::fmt::Display for TestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TestError::Cancelled => write!(f, "Test cancelled"),
            TestError::Permission(s) | TestError::Other(s) => write!(f, "{s}"),
        }
    }
}

#[derive(Clone)]
pub struct SpeedTestRunner {
    pub state: Arc<Mutex<RunnerState>>,
    pub cancel_flag: Arc<AtomicBool>,
}

impl Default for SpeedTestRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl SpeedTestRunner {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(RunnerState::default())),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn reset_cancel(&self) {
        self.cancel_flag.store(false, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> RunnerState {
        self.state.lock().unwrap().clone()
    }

    fn build_agent(timeout_secs: u64) -> ureq::Agent {
        let t = Duration::from_secs(timeout_secs);
        ureq::AgentBuilder::new()
            .timeout_connect(t)
            .timeout_read(t)
            .timeout_write(t)
            .user_agent(USER_AGENT_BROWSER)
            .build()
    }

    fn apply_browser_headers(req: ureq::Request) -> ureq::Request {
        req.set("Accept", "*/*")
            .set("Accept-Language", "en-US,en;q=0.9")
            .set("Origin", "https://speed.cloudflare.com")
            .set("Referer", "https://speed.cloudflare.com/")
            .set("Cache-Control", "no-cache")
    }

    fn push_live_sample(&self, is_upload: bool, mbps: f64) {
        let mut st = self.state.lock().unwrap();
        let samples = if is_upload {
            &mut st.live_up_samples
        } else {
            &mut st.live_down_samples
        };
        samples.push(mbps);
        if samples.len() > 64 {
            let drain = samples.len() - 64;
            samples.drain(0..drain);
        }
    }

    fn update_cf_ray_colo(&self, cf_ray: Option<&str>) {
        let Some(raw) = cf_ray else {
            return;
        };
        if let Some((code, disp)) = parse_cf_ray_colo(raw) {
            let mut st = self.state.lock().unwrap();
            st.colo_code = code;
            st.colo_display = disp;
        }
    }

    pub fn fetch_network_meta(&self) {
        let (summary, iface_type, vpn_name, lan_ip) = detect_local_interface();
        {
            let mut st = self.state.lock().unwrap();
            st.iface_summary = summary;
            st.iface_type = iface_type;
            st.vpn_name = vpn_name;
            st.lan_ip = lan_ip;
        }

        let agent = Self::build_agent(8);
        if let Ok(resp) =
            Self::apply_browser_headers(agent.get("https://speed.cloudflare.com/meta")).call()
        {
            if resp.status() == 200 {
                if let Ok(data) = resp.into_json::<serde_json::Value>() {
                    let asn_str = data
                        .get("asn")
                        .and_then(|v| {
                            v.as_u64()
                                .map(|n| format!("AS{n}"))
                                .or_else(|| v.as_str().map(|s| format!("AS{s}")))
                        })
                        .unwrap_or_default();
                    let isp = data
                        .get("asOrganization")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| {
                            if asn_str.is_empty() {
                                "Unknown ISP".to_string()
                            } else {
                                asn_str.clone()
                            }
                        });
                    let loc_parts: Vec<&str> = ["city", "region", "country"]
                        .iter()
                        .filter_map(|k| data.get(*k).and_then(|v| v.as_str()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    let location = if loc_parts.is_empty() {
                        "Unknown Location".to_string()
                    } else {
                        loc_parts.join(", ")
                    };
                    let (colo_code, colo_disp) = parse_colo_info(data.get("colo"));
                    let ip = data
                        .get("clientIp")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown")
                        .to_string();

                    let mut st = self.state.lock().unwrap();
                    st.isp = isp;
                    st.asn = asn_str;
                    st.location = location;
                    st.ip = ip;
                    st.colo_code = colo_code;
                    st.colo_display = colo_disp;
                    st.edge_server = "speed.cloudflare.com (Anycast)".to_string();
                    st.tls_version = "TLS 1.3".to_string();
                    return;
                }
            }
        }

        if let Ok(resp) = agent.get("https://ipinfo.io/json").call() {
            if resp.status() == 200 {
                if let Ok(data) = resp.into_json::<serde_json::Value>() {
                    let org = data
                        .get("org")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown ISP");
                    let (asn_str, isp) = if org.starts_with("AS") && org.contains(' ') {
                        let mut parts = org.splitn(2, ' ');
                        (
                            parts.next().unwrap_or("").to_string(),
                            parts.next().unwrap_or(org).to_string(),
                        )
                    } else {
                        (String::new(), org.to_string())
                    };
                    let loc_parts: Vec<&str> = ["city", "region", "country"]
                        .iter()
                        .filter_map(|k| data.get(*k).and_then(|v| v.as_str()))
                        .filter(|s| !s.is_empty())
                        .collect();
                    let location = if loc_parts.is_empty() {
                        "Unknown".to_string()
                    } else {
                        loc_parts.join(", ")
                    };
                    let (colo_code, colo_disp) =
                        parse_colo_info(Some(&serde_json::Value::String("Fallback".to_string())));
                    let ip = data
                        .get("ip")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Unknown")
                        .to_string();

                    let mut st = self.state.lock().unwrap();
                    st.isp = isp;
                    st.asn = asn_str;
                    st.location = location;
                    st.ip = ip;
                    st.colo_code = colo_code;
                    st.colo_display = colo_disp;
                    st.tls_version = "TLS 1.3".to_string();
                    return;
                }
            }
        }

        let mut st = self.state.lock().unwrap();
        if st.isp == "Detecting ISP..." {
            st.isp = "Unavailable".to_string();
            st.location = "Unknown".to_string();
        }
    }

    #[allow(dead_code)]
    pub fn run_test_with_server(
        &self,
        server: &ServerSpec,
        down_bytes: u64,
        up_bytes: u64,
    ) -> Result<TestResult, TestError> {
        let opts = TestOptions {
            duration_secs: 8,
            streams: None,
            max_down_bytes: down_bytes,
            max_up_bytes: up_bytes,
            bufferbloat_mode: false,
        };
        self.run_test_with_options(server, opts)
    }

    pub fn run_test_with_options(
        &self,
        server: &ServerSpec,
        opts: TestOptions,
    ) -> Result<TestResult, TestError> {
        match self.run_server_test(server, opts) {
            Ok(res) => Ok(res),
            Err(TestError::Cancelled) => Err(TestError::Cancelled),
            Err(e) if server.is_cloudflare() => {
                if matches!(e, TestError::Permission(_)) || e.to_string().contains("403") {
                    let fallback = ServerSpec {
                        id: "hetzner-nbg1".to_string(),
                        name: "Hetzner Nuremberg (Fallback)".to_string(),
                        country: "DE".to_string(),
                        location: "Nuremberg, DE".to_string(),
                        provider: ProviderKind::StaticHttp,
                        host: "nbg1-speed.hetzner.com".to_string(),
                        ping_url: "https://nbg1-speed.hetzner.com/100MB.bin".to_string(),
                        down_url: "https://nbg1-speed.hetzner.com/100MB.bin".to_string(),
                        up_url: "https://postman-echo.com/post".to_string(),
                    };
                    self.run_server_test(&fallback, opts)
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }
    }

    fn run_server_test(
        &self,
        server: &ServerSpec,
        opts: TestOptions,
    ) -> Result<TestResult, TestError> {
        let agent = Self::build_agent(8);
        {
            let mut st = self.state.lock().unwrap();
            st.phase = TestPhase::Ping;
            st.status = if server.is_cloudflare() {
                "Measuring latency (ping)...".to_string()
            } else {
                format!("{} — Measuring latency...", server.name)
            };
            st.progress = 0.12;
            st.edge_server = server.edge_label();
            if !server.is_cloudflare() {
                st.colo_code = server.country.clone();
                st.colo_display = server.colo_label();
            }
        }

        let ping_agent = Self::build_agent(2);
        let do_ping_req = |ag: &ureq::Agent| -> Result<Option<String>, TestError> {
            let req = match server.provider {
                ProviderKind::Cloudflare => Self::apply_browser_headers(ag.get(&server.ping_url)),
                ProviderKind::LibreSpeed => ag
                    .get(&server.ping_url)
                    .set("User-Agent", USER_AGENT_BROWSER),
                ProviderKind::StaticHttp => ag
                    .head(&server.ping_url)
                    .set("User-Agent", USER_AGENT_BROWSER),
            };
            let resp = req.call().map_err(|e| match e {
                ureq::Error::Status(403, _) => TestError::Permission("HTTP 403".to_string()),
                ureq::Error::Status(code, _) => TestError::Other(format!("HTTP {code}")),
                other => TestError::Other(other.to_string()),
            })?;
            let cf_ray = resp.header("cf-ray").map(|s| s.to_string());
            let _ = std::io::copy(&mut resp.into_reader(), &mut std::io::sink());
            Ok(cf_ray)
        };

        // Warmup (still propagates HTTP 403 for Hetzner fallback)
        if let Some(ray) = do_ping_req(&agent)? {
            if server.is_cloudflare() {
                self.update_cf_ray_colo(Some(&ray));
            }
        }

        const HTTP_PING_PROBES: usize = 10;
        let ping_http_t0 = Instant::now();
        let mut pings: Vec<f64> = Vec::with_capacity(HTTP_PING_PROBES);
        let mut failed_probes: usize = 0;
        let mut last_ping_err: Option<TestError> = None;

        for i in 0..HTTP_PING_PROBES {
            if self.is_cancelled() {
                return Err(TestError::Cancelled);
            }
            let t0 = Instant::now();
            match do_ping_req(&ping_agent) {
                Ok(_) => {
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    pings.push(ms);
                    if let Some((med, _min, _max, jit, loss)) =
                        compute_latency_stats(&pings, failed_probes)
                    {
                        let mut st = self.state.lock().unwrap();
                        st.ping_val = format!("{med:.1}");
                        st.jitter_val = format!("{jit:.1}");
                        st.loss_val = format!("{loss:.1}");
                        st.loss_source = "http".to_string();
                        st.progress = 0.14 + (i as f64 + 1.0) * 0.014;
                    }
                }
                Err(TestError::Permission(msg)) => {
                    return Err(TestError::Permission(msg));
                }
                Err(e) => {
                    failed_probes += 1;
                    last_ping_err = Some(e);
                    if let Some((_med, _min, _max, _jit, loss)) =
                        compute_latency_stats(&pings, failed_probes)
                    {
                        let mut st = self.state.lock().unwrap();
                        st.loss_val = format!("{loss:.1}");
                        st.loss_source = "http".to_string();
                        st.progress = 0.14 + (i as f64 + 1.0) * 0.014;
                    }
                }
            }
        }

        let Some((ping_ms, ping_min_ms, ping_max_ms, jitter_ms, http_loss_pct)) =
            compute_latency_stats(&pings, failed_probes)
        else {
            return Err(last_ping_err
                .unwrap_or_else(|| TestError::Other("All latency probes failed".to_string())));
        };
        let ping_http_ms = ping_http_t0.elapsed().as_millis() as u64;

        // Prefer OS `ping` ICMP packet loss (true wire-level loss), falling back to HTTP probe loss.
        let icmp_t0 = Instant::now();
        let (packet_loss_pct, loss_source) = if self.is_cancelled() {
            return Err(TestError::Cancelled);
        } else if let Some(host) = extract_ping_host(&server.host)
            .or_else(|| extract_ping_host(&server.ping_url))
        {
            {
                let mut st = self.state.lock().unwrap();
                st.status = "Measuring packet loss (ICMP)...".to_string();
                st.progress = 0.28;
            }
            if let Some(icmp_loss) = measure_icmp_loss(&host, 10) {
                (icmp_loss, "icmp".to_string())
            } else {
                (http_loss_pct, "http".to_string())
            }
        } else {
            (http_loss_pct, "http".to_string())
        };
        let icmp_ms = icmp_t0.elapsed().as_millis() as u64;

        {
            let mut st = self.state.lock().unwrap();
            st.ping_val = format!("{ping_ms:.1}");
            st.jitter_val = format!("{jitter_ms:.1}");
            st.loss_val = format!("{packet_loss_pct:.1}");
            st.loss_source = loss_source.clone();
            st.progress = 0.30;
        }

        // Gateway baseline ping (bufferbloat mode only; zero internet traffic, fail-soft)
        let gw_ip = if opts.bufferbloat_mode {
            detect_default_gateway()
        } else {
            None
        };
        let gw_idle_ms = gw_ip.as_deref().and_then(|ip| ping_single_rtt_ms(ip, 500));

        // Download phase
        let duration_secs = opts.duration_secs.clamp(2, 60);
        let probe_interval_ms = if opts.bufferbloat_mode { 100 } else { 200 };
        {
            let mut st = self.state.lock().unwrap();
            st.phase = TestPhase::Download;
            st.status = if opts.bufferbloat_mode {
                format!("Bufferbloat download soak ({duration_secs}s)...")
            } else {
                format!("Testing download throughput ({duration_secs}s)...")
            };
        }

        let down_t0 = Instant::now();
        let down_probe = LoadedLatencyProbe::start(server, self.clone(), true, probe_interval_ms);
        let gw_down_probe = gw_ip
            .as_deref()
            .map(|ip| GatewayProbe::start(ip, self.clone()));
        let down_res = self.run_download_phase(server, opts);
        let down_latency_stats = down_probe.stop_and_stats();
        let gw_down_ms = gw_down_probe.and_then(|p| p.stop_and_median());
        let down_latency_ms = down_latency_stats.as_ref().map(|s| s.median_ms);
        let down_ms = down_t0.elapsed().as_millis() as u64;
        let (down_mbps, actual_down_mb, down_streams) = down_res?;
        if let Some(ms) = down_latency_ms {
            let mut st = self.state.lock().unwrap();
            st.down_latency_val = format!("{ms:.1}");
        }

        // Upload phase
        if self.is_cancelled() {
            return Err(TestError::Cancelled);
        }
        {
            let mut st = self.state.lock().unwrap();
            st.phase = TestPhase::Upload;
            st.status = if opts.bufferbloat_mode {
                format!("Bufferbloat upload soak ({duration_secs}s)...")
            } else {
                format!("Testing upload throughput ({duration_secs}s)...")
            };
        }

        let up_t0 = Instant::now();
        let up_probe = LoadedLatencyProbe::start(server, self.clone(), false, probe_interval_ms);
        let gw_up_probe = gw_ip
            .as_deref()
            .map(|ip| GatewayProbe::start(ip, self.clone()));
        let up_res = self.run_upload_phase(server, opts);
        let up_latency_stats = up_probe.stop_and_stats();
        let gw_up_ms = gw_up_probe.and_then(|p| p.stop_and_median());
        let up_latency_ms = up_latency_stats.as_ref().map(|s| s.median_ms);
        let up_ms = up_t0.elapsed().as_millis() as u64;
        let (up_mbps, actual_up_mb, up_streams) = up_res?;
        if let Some(ms) = up_latency_ms {
            let mut st = self.state.lock().unwrap();
            st.up_latency_val = format!("{ms:.1}");
        }

        let gateway = if let Some(ip) = gw_ip {
            let is_wifi = self
                .state
                .lock()
                .unwrap()
                .iface_type
                .eq_ignore_ascii_case("wi-fi");
            let inet_bloat = compute_blip_score(
                ping_ms,
                down_latency_ms,
                up_latency_ms,
                down_latency_stats.as_ref().map(|s| s.p95_ms),
                up_latency_stats.as_ref().map(|s| s.p95_ms),
            )
            .map(|b| b.basis_ms);
            let diagnosis =
                diagnose_bufferbloat(gw_idle_ms, gw_down_ms, gw_up_ms, inet_bloat, is_wifi);
            Some(GatewayReport {
                ip,
                idle_ms: gw_idle_ms.map(|v| (v * 10.0).round() / 10.0),
                down_ms: gw_down_ms.map(|v| (v * 10.0).round() / 10.0),
                up_ms: gw_up_ms.map(|v| (v * 10.0).round() / 10.0),
                diagnosis,
            })
        } else {
            None
        };

        Ok(TestResult {
            ping_ms,
            down_mbps,
            up_mbps,
            actual_down_mb,
            actual_up_mb,
            jitter_ms: Some(jitter_ms),
            packet_loss_pct: Some(packet_loss_pct),
            ping_min_ms: Some(ping_min_ms),
            ping_max_ms: Some(ping_max_ms),
            loss_source: Some(loss_source),
            down_latency_ms,
            up_latency_ms,
            down_latency_stats,
            up_latency_stats,
            gateway,
            down_streams: Some(down_streams),
            up_streams: Some(up_streams),
            timings: PhaseTimings {
                ping_http_ms,
                icmp_ms,
                down_ms,
                up_ms,
            },
        })
    }

    fn run_download_phase(
        &self,
        server: &ServerSpec,
        opts: TestOptions,
    ) -> Result<(f64, f64, usize), TestError> {
        let duration = Duration::from_secs(opts.duration_secs.clamp(2, 60));
        let max_bytes = opts.max_down_bytes.max(1_000_000);
        let initial_streams = opts.streams.unwrap_or(2).clamp(1, 16);

        let total_bytes = Arc::new(AtomicU64::new(0));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let first_byte = Arc::new(AtomicBool::new(false));
        let active_workers = Arc::new(AtomicUsize::new(0));
        let first_err: Arc<Mutex<Option<TestError>>> = Arc::new(Mutex::new(None));

        let spawn_worker = |handles: &mut Vec<std::thread::JoinHandle<()>>, worker_idx: usize| {
            let runner = self.clone();
            let srv = server.clone();
            let total = total_bytes.clone();
            let stop = stop_flag.clone();
            let fb = first_byte.clone();
            let active = active_workers.clone();
            let err_slot = first_err.clone();
            active.fetch_add(1, Ordering::Relaxed);
            handles.push(std::thread::spawn(move || {
                let ag = SpeedTestRunner::build_agent(6);
                let mut buf = vec![0u8; 262_144];
                let mut use_range = srv.provider == ProviderKind::StaticHttp;
                let mut range_offset: u64 = (worker_idx as u64) * 25_000_000;

                while !stop.load(Ordering::Relaxed) && !runner.is_cancelled() {
                    let cur = total.load(Ordering::Relaxed);
                    if cur >= max_bytes {
                        break;
                    }
                    let req = match srv.provider {
                        ProviderKind::Cloudflare => SpeedTestRunner::apply_browser_headers(
                            ag.get(&format!("{}?bytes=50000000", srv.down_url)),
                        ),
                        ProviderKind::LibreSpeed => {
                            let sep = if srv.down_url.contains('?') { '&' } else { '?' };
                            ag.get(&format!("{}{}ckSize=50", srv.down_url, sep))
                                .set("User-Agent", USER_AGENT_BROWSER)
                        }
                        ProviderKind::StaticHttp => {
                            let mut r = ag
                                .get(&srv.down_url)
                                .set("User-Agent", USER_AGENT_BROWSER);
                            if use_range {
                                let end = range_offset + 25_000_000 - 1;
                                r = r.set("Range", &format!("bytes={range_offset}-{end}"));
                            }
                            r
                        }
                    };

                    match req.call() {
                        Ok(resp) => {
                            if srv.is_cloudflare() {
                                runner.update_cf_ray_colo(resp.header("cf-ray"));
                            }
                            if use_range && resp.status() == 200 {
                                // Server ignored Range and returned full resource; avoid looping Range headers.
                                use_range = false;
                            } else if use_range {
                                range_offset = (range_offset + 25_000_000) % 100_000_000;
                            }
                            let mut reader = resp.into_reader();
                            loop {
                                if stop.load(Ordering::Relaxed)
                                    || runner.is_cancelled()
                                    || total.load(Ordering::Relaxed) >= max_bytes
                                {
                                    break;
                                }
                                match reader.read(&mut buf) {
                                    Ok(0) => break,
                                    Ok(n) => {
                                        fb.store(true, Ordering::Relaxed);
                                        total.fetch_add(n as u64, Ordering::Relaxed);
                                    }
                                    Err(e) => {
                                        if total.load(Ordering::Relaxed) == 0 {
                                            let mut slot = err_slot.lock().unwrap();
                                            if slot.is_none() {
                                                *slot = Some(TestError::Other(e.to_string()));
                                            }
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        Err(ureq::Error::Status(403, _)) => {
                            let mut slot = err_slot.lock().unwrap();
                            if slot.is_none() {
                                *slot = Some(TestError::Permission("HTTP 403".to_string()));
                            }
                            break;
                        }
                        Err(e) => {
                            if total.load(Ordering::Relaxed) == 0 {
                                let mut slot = err_slot.lock().unwrap();
                                if slot.is_none() {
                                    *slot = Some(TestError::Other(format!("Download failed: {e}")));
                                }
                            }
                            break;
                        }
                    }
                }
                active.fetch_sub(1, Ordering::Relaxed);
            }));
        };

        let mut handles = Vec::new();
        for idx in 0..initial_streams {
            spawn_worker(&mut handles, idx);
        }

        // Wait briefly for first payload byte (up to 15s) so handshake isn't counted.
        let wait_t0 = Instant::now();
        while !first_byte.load(Ordering::Relaxed) {
            if self.is_cancelled() {
                stop_flag.store(true, Ordering::Relaxed);
                for h in handles {
                    let _ = h.join();
                }
                return Err(TestError::Cancelled);
            }
            if active_workers.load(Ordering::Relaxed) == 0
                || wait_t0.elapsed() >= Duration::from_secs(8)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        let phase_t0 = Instant::now();
        let mut last_tick = phase_t0;
        let mut last_bytes: u64 = 0;
        let mut slices: Vec<(f64, f64)> = Vec::new();
        let mut scaled = opts.streams.is_some();

        loop {
            if self.is_cancelled() {
                stop_flag.store(true, Ordering::Relaxed);
                for h in handles {
                    let _ = h.join();
                }
                return Err(TestError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
            let now = Instant::now();
            let elapsed = now.duration_since(phase_t0);
            let elapsed_secs = elapsed.as_secs_f64();
            let dt = now.duration_since(last_tick).as_secs_f64().max(0.001);
            let cur_bytes = total_bytes.load(Ordering::Relaxed);
            let delta = cur_bytes.saturating_sub(last_bytes);
            let inst_mbps = (delta as f64 * 8.0) / (dt * 1_000_000.0);
            last_tick = now;
            last_bytes = cur_bytes;

            slices.push((elapsed_secs, inst_mbps));
            self.push_live_sample(false, inst_mbps);

            let live_mbps = compute_steady_state_mbps(&slices, cur_bytes, elapsed_secs);
            let frac = (elapsed_secs / duration.as_secs_f64()).min(1.0);
            {
                let mut st = self.state.lock().unwrap();
                st.down_val = format!("{live_mbps:.2}");
                st.progress = 0.30 + frac * 0.35;
            }

            if !scaled && elapsed_secs >= 0.6 {
                scaled = true;
                let target = adaptive_target_streams(live_mbps);
                if target > handles.len() {
                    for idx in handles.len()..target {
                        spawn_worker(&mut handles, idx);
                    }
                }
            }

            if elapsed >= duration
                || cur_bytes >= max_bytes
                || active_workers.load(Ordering::Relaxed) == 0
            {
                break;
            }
        }

        stop_flag.store(true, Ordering::Relaxed);
        let used_streams = handles.len();
        join_with_grace(&active_workers, handles, 350);

        if self.is_cancelled() {
            return Err(TestError::Cancelled);
        }

        let final_bytes = total_bytes.load(Ordering::Relaxed);
        if final_bytes == 0 {
            let err = first_err
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| TestError::Other("Download failed: 0 bytes received".to_string()));
            return Err(err);
        }

        let total_secs = phase_t0.elapsed().as_secs_f64().max(0.001);
        let down_mbps = compute_steady_state_mbps(&slices, final_bytes, total_secs);
        let actual_down_mb = final_bytes as f64 / 1_000_000.0;
        Ok((down_mbps, actual_down_mb, used_streams))
    }

    fn run_upload_phase(
        &self,
        server: &ServerSpec,
        opts: TestOptions,
    ) -> Result<(f64, f64, usize), TestError> {
        let is_postman = server.up_url.contains("postman-echo.com");
        let duration = Duration::from_secs(opts.duration_secs.clamp(2, 60));
        let max_bytes = if is_postman {
            opts.max_up_bytes.min(15_000_000)
        } else {
            opts.max_up_bytes.max(1_000_000)
        };
        let initial_streams = if is_postman {
            1
        } else {
            opts.streams.unwrap_or(2).clamp(1, 16)
        };

        let total_bytes = Arc::new(AtomicU64::new(0));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let first_byte = Arc::new(AtomicBool::new(false));
        let active_workers = Arc::new(AtomicUsize::new(0));
        let first_err: Arc<Mutex<Option<TestError>>> = Arc::new(Mutex::new(None));
        let fill_buf = Arc::new(vec![b'0'; 262_144]);

        let spawn_worker = |handles: &mut Vec<std::thread::JoinHandle<()>>, chunk_bytes: u64| {
            let runner = self.clone();
            let srv = server.clone();
            let total = total_bytes.clone();
            let stop = stop_flag.clone();
            let fb = first_byte.clone();
            let active = active_workers.clone();
            let err_slot = first_err.clone();
            let fbuf = fill_buf.clone();
            active.fetch_add(1, Ordering::Relaxed);
            handles.push(std::thread::spawn(move || {
                let ag = SpeedTestRunner::build_agent(6);
                while !stop.load(Ordering::Relaxed) && !runner.is_cancelled() {
                    let cur = total.load(Ordering::Relaxed);
                    if cur >= max_bytes {
                        break;
                    }
                    let this_chunk = chunk_bytes.min(max_bytes - cur);
                    if this_chunk == 0 {
                        break;
                    }
                    let reader = UploadStreamReader::new(
                        this_chunk,
                        runner.clone(),
                        total.clone(),
                        stop.clone(),
                        fb.clone(),
                        fbuf.clone(),
                    );
                    let mut req = match srv.provider {
                        ProviderKind::Cloudflare => {
                            SpeedTestRunner::apply_browser_headers(ag.post(&srv.up_url))
                        }
                        _ => ag
                            .post(&srv.up_url)
                            .set("User-Agent", USER_AGENT_BROWSER),
                    };
                    req = req
                        .set("Content-Type", "application/octet-stream")
                        .set("Content-Length", &this_chunk.to_string());

                    match req.send(reader) {
                        Ok(resp) => {
                            if srv.is_cloudflare() {
                                runner.update_cf_ray_colo(resp.header("cf-ray"));
                            }
                            let _ = std::io::copy(&mut resp.into_reader(), &mut std::io::sink());
                        }
                        Err(e) => {
                            if total.load(Ordering::Relaxed) == 0 && !stop.load(Ordering::Relaxed) {
                                let mut slot = err_slot.lock().unwrap();
                                if slot.is_none() {
                                    *slot = Some(TestError::Other(format!("Upload failed: {e}")));
                                }
                            }
                            break;
                        }
                    }
                }
                active.fetch_sub(1, Ordering::Relaxed);
            }));
        };

        let init_chunk = 2_000_000;
        let mut handles = Vec::new();
        for _ in 0..initial_streams {
            spawn_worker(&mut handles, init_chunk);
        }

        let wait_t0 = Instant::now();
        while !first_byte.load(Ordering::Relaxed) {
            if self.is_cancelled() {
                stop_flag.store(true, Ordering::Relaxed);
                for h in handles {
                    let _ = h.join();
                }
                return Err(TestError::Cancelled);
            }
            if active_workers.load(Ordering::Relaxed) == 0
                || wait_t0.elapsed() >= Duration::from_secs(8)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }

        let phase_t0 = Instant::now();
        let mut last_tick = phase_t0;
        let mut last_bytes: u64 = 0;
        let mut warmup_mark: Option<(f64, u64)> = None;
        let mut scaled = opts.streams.is_some() || is_postman;

        loop {
            if self.is_cancelled() {
                stop_flag.store(true, Ordering::Relaxed);
                for h in handles {
                    let _ = h.join();
                }
                return Err(TestError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(100));
            let now = Instant::now();
            let elapsed = now.duration_since(phase_t0);
            let elapsed_secs = elapsed.as_secs_f64();
            let dt = now.duration_since(last_tick).as_secs_f64().max(0.001);
            let cur_bytes = total_bytes.load(Ordering::Relaxed);
            let delta = cur_bytes.saturating_sub(last_bytes);
            let inst_mbps = (delta as f64 * 8.0) / (dt * 1_000_000.0);
            last_tick = now;
            last_bytes = cur_bytes;

            self.push_live_sample(true, inst_mbps);

            if warmup_mark.is_none() && elapsed_secs >= 1.2 {
                warmup_mark = Some((elapsed_secs, cur_bytes));
            }
            let live_mbps = match warmup_mark {
                Some((wt, wb)) if elapsed_secs - wt >= 0.5 => {
                    let s_bytes = cur_bytes.saturating_sub(wb);
                    let s_secs = (elapsed_secs - wt).max(0.001);
                    (s_bytes as f64 * 8.0) / (s_secs * 1_000_000.0)
                }
                _ => (cur_bytes as f64 * 8.0) / (elapsed_secs.max(0.001) * 1_000_000.0),
            };
            let frac = (elapsed_secs / duration.as_secs_f64()).min(1.0);
            {
                let mut st = self.state.lock().unwrap();
                st.up_val = format!("{live_mbps:.2}");
                st.progress = 0.65 + frac * 0.33;
            }

            if !scaled && elapsed_secs >= 0.6 {
                scaled = true;
                let target = adaptive_target_streams(live_mbps);
                let extra_chunk = if live_mbps >= 100.0 {
                    4_000_000
                } else {
                    2_000_000
                };
                if target > handles.len() {
                    for _ in handles.len()..target {
                        spawn_worker(&mut handles, extra_chunk);
                    }
                }
            }

            if elapsed >= duration
                || cur_bytes >= max_bytes
                || active_workers.load(Ordering::Relaxed) == 0
            {
                break;
            }
        }

        stop_flag.store(true, Ordering::Relaxed);
        {
            let mut st = self.state.lock().unwrap();
            st.progress = 0.99;
        }
        let used_streams = handles.len();
        join_with_grace(&active_workers, handles, 350);

        if self.is_cancelled() {
            return Err(TestError::Cancelled);
        }

        let final_bytes = total_bytes.load(Ordering::Relaxed);
        if final_bytes == 0 {
            let err = first_err
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| TestError::Other("Upload failed: 0 bytes sent".to_string()));
            return Err(err);
        }

        let total_secs = phase_t0.elapsed().as_secs_f64().max(0.001);
        let up_mbps = match warmup_mark {
            Some((wt, wb)) if total_secs - wt >= 1.5 && final_bytes > wb => {
                let s_bytes = final_bytes - wb;
                let s_secs = (total_secs - wt).max(0.001);
                (s_bytes as f64 * 8.0) / (s_secs * 1_000_000.0)
            }
            _ => (final_bytes as f64 * 8.0) / (total_secs * 1_000_000.0),
        };
        let actual_up_mb = final_bytes as f64 / 1_000_000.0;
        Ok((up_mbps, actual_up_mb, used_streams))
    }
}

/// Wait briefly for worker threads to exit after `stop_flag` is set, then detach any
/// workers still blocked on synchronous kernel I/O so the UI never freezes at 98%.
fn join_with_grace(
    active_workers: &AtomicUsize,
    handles: Vec<std::thread::JoinHandle<()>>,
    grace_ms: u64,
) {
    let deadline = Instant::now() + Duration::from_millis(grace_ms);
    while active_workers.load(Ordering::Relaxed) > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(15));
    }
    for h in handles {
        if h.is_finished() {
            let _ = h.join();
        }
    }
}

/// Choose target parallel stream count based on observed throughput (Mbps).
pub fn adaptive_target_streams(mbps: f64) -> usize {
    if mbps >= 500.0 {
        8
    } else if mbps >= 100.0 {
        6
    } else if mbps >= 15.0 {
        4
    } else {
        2
    }
}

/// Compute sustained steady-state Mbps from 100ms `(elapsed_secs, mbps)` slices.
/// Excludes the initial 1.2s TCP slow-start warmup when >= 1.5s of steady-state
/// slices exist, then applies a 10% trimmed mean (dropping top/bottom 10%).
/// Falls back to raw `total_bytes / total_secs` for short or ultra-slow runs.
pub fn compute_steady_state_mbps(
    slices: &[(f64, f64)],
    total_bytes: u64,
    total_secs: f64,
) -> f64 {
    if total_bytes == 0 || total_secs <= 0.0 {
        return 0.0;
    }
    let steady: Vec<f64> = slices
        .iter()
        .filter(|&&(t, m)| t >= 1.2 && m.is_finite() && m >= 0.0)
        .map(|&(_, m)| m)
        .collect();
    let mut vals = if steady.len() >= 15 {
        steady
    } else {
        let all_valid: Vec<f64> = slices
            .iter()
            .filter(|&&(_, m)| m.is_finite() && m >= 0.0)
            .map(|&(_, m)| m)
            .collect();
        if all_valid.len() >= 6 {
            all_valid
        } else {
            return (total_bytes as f64 * 8.0) / (total_secs.max(0.001) * 1_000_000.0);
        }
    };
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let trim = vals.len() / 10;
    let slice = &vals[trim..vals.len() - trim];
    if slice.is_empty() {
        return (total_bytes as f64 * 8.0) / (total_secs.max(0.001) * 1_000_000.0);
    }
    slice.iter().sum::<f64>() / slice.len() as f64
}

/// Extract Cloudflare edge IATA code and display string from a `cf-ray` header.
pub fn parse_cf_ray_colo(header: &str) -> Option<(String, String)> {
    let suffix = header.trim().rsplit('-').next()?.trim();
    if suffix.len() == 3 && suffix.chars().all(|c| c.is_ascii_alphabetic()) {
        let code = suffix.to_uppercase();
        Some(parse_colo_info(Some(&serde_json::Value::String(code))))
    } else {
        None
    }
}

pub(crate) struct UploadStreamReader {
    total: u64,
    sent: u64,
    runner: SpeedTestRunner,
    shared_bytes: Arc<AtomicU64>,
    stop_flag: Arc<AtomicBool>,
    first_byte: Arc<AtomicBool>,
    fill_buf: Arc<Vec<u8>>,
}

impl UploadStreamReader {
    pub(crate) fn new(
        total: u64,
        runner: SpeedTestRunner,
        shared_bytes: Arc<AtomicU64>,
        stop_flag: Arc<AtomicBool>,
        first_byte: Arc<AtomicBool>,
        fill_buf: Arc<Vec<u8>>,
    ) -> Self {
        Self {
            total,
            sent: 0,
            runner,
            shared_bytes,
            stop_flag,
            first_byte,
            fill_buf,
        }
    }
}

impl Read for UploadStreamReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.runner.is_cancelled() || self.stop_flag.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionAborted,
                "stopped",
            ));
        }
        let rem = self.total.saturating_sub(self.sent);
        if rem == 0 {
            return Ok(0);
        }
        let n = (buf.len() as u64)
            .min(rem)
            .min(self.fill_buf.len() as u64) as usize;
        buf[..n].copy_from_slice(&self.fill_buf[..n]);
        self.sent += n as u64;
        self.first_byte.store(true, Ordering::Relaxed);
        self.shared_bytes.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

fn is_vpn_iface(name: &str) -> bool {
    let low = name.to_lowercase();
    VPN_PREFIXES.iter().any(|p| low.starts_with(p))
}

fn classify_physical_iface(iface: &str) -> (String, String) {
    if iface.is_empty() {
        return ("Default Route".to_string(), "Network".to_string());
    }
    let low = iface.to_lowercase();
    if cfg!(target_os = "linux") {
        let wireless_path = format!("/sys/class/net/{iface}/wireless");
        if Path::new(&wireless_path).exists() || low.starts_with("wl") {
            return (format!("Wi-Fi ({iface})"), "Wi-Fi".to_string());
        }
    }
    if cfg!(target_os = "macos") {
        let mut iface_type = if iface == "en0" {
            "Wi-Fi".to_string()
        } else if iface.starts_with("en") {
            "Ethernet".to_string()
        } else {
            "Network".to_string()
        };
        if let Ok(out) = Command::new("networksetup")
            .arg("-listallhardwareports")
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                let lines: Vec<&str> = text.lines().collect();
                for window in lines.windows(2) {
                    if let Some(port) = window[0].strip_prefix("Hardware Port:") {
                        if let Some(dev) = window[1].strip_prefix("Device:") {
                            if dev.trim() == iface {
                                let p = port.trim();
                                iface_type = if p.contains("Wi-Fi") {
                                    "Wi-Fi".to_string()
                                } else if p.contains("Ethernet") || p.contains("LAN") {
                                    "Ethernet".to_string()
                                } else {
                                    p.to_string()
                                };
                                break;
                            }
                        }
                    }
                }
            }
        }
        return (format!("{iface_type} ({iface})"), iface_type);
    }
    if low.starts_with("en") || low.starts_with("eth") {
        return (format!("Ethernet ({iface})"), "Ethernet".to_string());
    }
    if low.starts_with("wwan") || low.starts_with("rmnet") || low.starts_with("usb") {
        return (format!("Cellular ({iface})"), "Cellular".to_string());
    }
    (iface.to_string(), "Network".to_string())
}

pub fn detect_local_interface() -> (String, String, String, String) {
    let mut lan_ip = "Unavailable".to_string();
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("1.1.1.1:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                lan_ip = addr.ip().to_string();
            }
        }
    }

    let mut default_iface = String::new();
    let mut physical_fallback = String::new();
    let mut active_tunnels: Vec<String> = Vec::new();

    if cfg!(target_os = "linux") {
        if let Ok(content) = std::fs::read_to_string("/proc/net/route") {
            for line in content.lines().skip(1) {
                let parts: Vec<&str> = line.split_whitespace().collect();
                if parts.len() >= 4 && parts[1] == "00000000" {
                    if let Ok(flags) = u32::from_str_radix(parts[3], 16) {
                        if flags & 2 != 0 {
                            let cand = parts[0];
                            if default_iface.is_empty() {
                                default_iface = cand.to_string();
                            }
                            if !is_vpn_iface(cand) && physical_fallback.is_empty() {
                                physical_fallback = cand.to_string();
                            }
                        }
                    }
                }
            }
        }
        if default_iface.is_empty() {
            if let Ok(out) = Command::new("ip")
                .args(["route", "get", "1.1.1.1"])
                .output()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                let words: Vec<&str> = text.split_whitespace().collect();
                for w in words.windows(2) {
                    if w[0] == "dev" {
                        default_iface = w[1].to_string();
                        break;
                    }
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir("/sys/class/net") {
            let mut names: Vec<String> = entries
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect();
            names.sort();
            for net_if in names {
                if net_if == "lo" {
                    continue;
                }
                let state_path = format!("/sys/class/net/{net_if}/operstate");
                let state = std::fs::read_to_string(state_path)
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|_| "unknown".to_string());
                if is_vpn_iface(&net_if) {
                    if state == "up" || state == "unknown" {
                        active_tunnels.push(net_if);
                    }
                } else if physical_fallback.is_empty() && state == "up" {
                    physical_fallback = net_if;
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        if let Ok(out) = Command::new("route")
            .args(["-n", "get", "1.1.1.1"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(rest) = line.trim().strip_prefix("interface:") {
                    default_iface = rest.trim().to_string();
                    break;
                }
            }
        }
        if let Ok(out) = Command::new("ifconfig").output() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut cur_if = String::new();
            for line in text.lines() {
                if !line.is_empty() && !line.starts_with(char::is_whitespace) {
                    if let Some((name, _)) = line.split_once(':') {
                        cur_if = name.to_string();
                    }
                } else if !cur_if.is_empty()
                    && line.contains("inet ")
                    && !line.contains("127.0.0.1")
                {
                    if is_vpn_iface(&cur_if) {
                        if !active_tunnels.contains(&cur_if) {
                            active_tunnels.push(cur_if.clone());
                        }
                    } else if physical_fallback.is_empty() && cur_if.starts_with("en") {
                        physical_fallback = cur_if.clone();
                    }
                }
            }
        }
    } else if cfg!(target_os = "windows") {
        if let Ok(out) = Command::new("netsh")
            .args(["interface", "show", "interface"])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            let (win_iface, win_vpn) = parse_windows_netsh_interfaces(&text);
            if !win_iface.is_empty() {
                physical_fallback = win_iface.clone();
                default_iface = win_iface;
            }
            if let Some(vpn) = win_vpn {
                active_tunnels.push(vpn);
            }
        }
    }

    let mut vpn_name = String::new();
    let mut phys_iface = default_iface.clone();
    if is_vpn_iface(&default_iface) {
        vpn_name = default_iface;
        phys_iface = physical_fallback;
    } else if !active_tunnels.is_empty() {
        vpn_name = active_tunnels[0].clone();
    }

    let (iface_summary, iface_type) = if cfg!(target_os = "windows") && !phys_iface.is_empty() {
        classify_windows_iface(&phys_iface)
    } else if !phys_iface.is_empty() {
        classify_physical_iface(&phys_iface)
    } else if !vpn_name.is_empty() {
        ("Tunnel Route".to_string(), "Tunnel".to_string())
    } else {
        ("Default Route".to_string(), "Network".to_string())
    };

    (iface_summary, iface_type, vpn_name, lan_ip)
}

fn is_windows_vpn_name(name: &str) -> bool {
    let low = name.to_lowercase();
    [
        "wireguard",
        "wintun",
        "tap",
        "tun",
        "tailscale",
        "vpn",
        "proton",
        "nord",
        "mullvad",
        "zerotier",
        "warp",
        "cloudflare",
        "openvpn",
    ]
    .iter()
    .any(|k| low.contains(k))
}

/// Parse connected physical adapter and optional active VPN adapter from
/// `netsh interface show interface` output on Windows.
pub fn parse_windows_netsh_interfaces(output: &str) -> (String, Option<String>) {
    let mut wifi = String::new();
    let mut eth = String::new();
    let mut other = String::new();
    let mut vpn: Option<String> = None;

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("Admin State")
            || trimmed.starts_with("---")
        {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let state = cols[1].to_lowercase();
        if state != "connected" {
            continue;
        }
        // Interface name can contain spaces (e.g., "Wi-Fi", "Ethernet 2", "Local Area Connection").
        let name = cols[3..].join(" ");
        if is_windows_vpn_name(&name) {
            if vpn.is_none() {
                vpn = Some(name);
            }
            continue;
        }
        let low = name.to_lowercase();
        if (low.contains("wi-fi") || low.contains("wifi") || low.contains("wireless"))
            && wifi.is_empty()
        {
            wifi = name;
        } else if (low.contains("ethernet") || low.contains("lan")) && eth.is_empty() {
            eth = name;
        } else if other.is_empty() {
            other = name;
        }
    }

    let phys = if !eth.is_empty() {
        eth
    } else if !wifi.is_empty() {
        wifi
    } else {
        other
    };
    (phys, vpn)
}

/// Classify a Windows network adapter name into `(display_summary, media_type)`.
pub fn classify_windows_iface(name: &str) -> (String, String) {
    let low = name.to_lowercase();
    if low.contains("wi-fi") || low.contains("wifi") || low.contains("wireless") {
        (format!("Wi-Fi ({name})"), "Wi-Fi".to_string())
    } else if low.contains("ethernet") || low.contains("lan") {
        (format!("Ethernet ({name})"), "Ethernet".to_string())
    } else if low.contains("cellular") || low.contains("mobile") || low.contains("lte") {
        (format!("Cellular ({name})"), "Cellular".to_string())
    } else {
        (name.to_string(), "Network".to_string())
    }
}

/// Compute (median_ms, min_ms, max_ms, jitter_ms, loss_pct) from ordered successful RTTs
/// and the count of failed/timed-out probes. Returns `None` if no probes succeeded.
pub fn compute_latency_stats(samples: &[f64], failed: usize) -> Option<(f64, f64, f64, f64, f64)> {
    if samples.is_empty() {
        return None;
    }
    let total = samples.len() + failed;
    let loss_pct = (failed as f64 / total as f64) * 100.0;
    let jitter = if samples.len() >= 2 {
        let sum: f64 = samples.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
        sum / (samples.len() - 1) as f64
    } else {
        0.0
    };
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let median = sorted[sorted.len() / 2];
    let min = sorted[0];
    let max = sorted[sorted.len() - 1];
    Some((median, min, max, jitter, loss_pct))
}

/// Extract a bare hostname/IP suitable for `ping` from a host string or URL.
pub fn extract_ping_host(host_or_url: &str) -> Option<String> {
    let s = host_or_url.trim();
    if s.is_empty() {
        return None;
    }
    let s = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .unwrap_or(s);
    let authority = s.split('/').next().unwrap_or(s);
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .map(|h| h.trim_start_matches('['))
            .unwrap_or(authority)
    } else {
        authority.split(':').next().unwrap_or(authority)
    };
    let host = host.trim();
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return None;
    }
    Some(host.to_string())
}

/// Parse packet loss percentage from standard macOS, Linux, FreeBSD, or Windows `ping` output.
pub fn parse_icmp_packet_loss(output: &str) -> Option<f64> {
    for line in output.lines() {
        let low = line.to_lowercase();
        // Unix (macOS / Linux / FreeBSD): "... 10.0% packet loss" or "... 0% packet loss"
        if let Some(idx) = low.find("% packet loss") {
            let prefix = &low[..idx];
            let token = prefix
                .split(|c: char| c.is_whitespace() || c == ',')
                .next_back()?
                .trim();
            if let Ok(val) = token.parse::<f64>() {
                if val.is_finite() && (0.0..=100.0).contains(&val) {
                    return Some(val);
                }
            }
        }
        // Windows: "Packets: Sent = 10, Received = 9, Lost = 1 (10% loss),"
        if let Some(idx) = low.find("% loss)") {
            let prefix = &low[..idx];
            let token = prefix
                .split(|c: char| c.is_whitespace() || c == '(')
                .next_back()?
                .trim();
            if let Ok(val) = token.parse::<f64>() {
                if val.is_finite() && (0.0..=100.0).contains(&val) {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn measure_icmp_loss(host: &str, count: u32) -> Option<f64> {
    let count_str = count.to_string();
    let out = if cfg!(target_os = "windows") {
        Command::new("ping")
            .args(["-n", &count_str, "-w", "1000", host])
            .output()
            .ok()?
    } else {
        let wait_val = if cfg!(target_os = "macos") || cfg!(target_os = "freebsd") {
            "1000"
        } else {
            "1"
        };
        Command::new("ping")
            .args(["-n", "-c", &count_str, "-i", "0.2", "-W", wait_val, host])
            .output()
            .ok()?
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    parse_icmp_packet_loss(&stdout).or_else(|| parse_icmp_packet_loss(&stderr))
}

struct LoadedLatencyProbe {
    stop_flag: Arc<AtomicBool>,
    done_flag: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<(f64, f64)>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl LoadedLatencyProbe {
    fn start(
        server: &ServerSpec,
        runner: SpeedTestRunner,
        is_download: bool,
        interval_ms: u64,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let done_flag = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let stop_bg = stop_flag.clone();
        let done_bg = done_flag.clone();
        let samples_bg = samples.clone();
        let ping_url = server.ping_url.clone();
        let provider = server.provider;
        let slices = (interval_ms / 50).max(1);
        let handle = std::thread::spawn(move || {
            let ag = SpeedTestRunner::build_agent(2);
            // Warm up keep-alive TLS/TCP connection once so handshake doesn't skew loaded latency.
            let warmup_req = match provider {
                ProviderKind::Cloudflare => SpeedTestRunner::apply_browser_headers(ag.get(&ping_url)),
                ProviderKind::LibreSpeed => ag.get(&ping_url).set("User-Agent", USER_AGENT_BROWSER),
                ProviderKind::StaticHttp => ag.head(&ping_url).set("User-Agent", USER_AGENT_BROWSER),
            };
            if let Ok(resp) = warmup_req.call() {
                let _ = std::io::copy(&mut resp.into_reader(), &mut std::io::sink());
            }

            let start_t0 = Instant::now();
            while !stop_bg.load(Ordering::Relaxed) && !runner.is_cancelled() {
                let t0 = Instant::now();
                let req = match provider {
                    ProviderKind::Cloudflare => SpeedTestRunner::apply_browser_headers(ag.get(&ping_url)),
                    ProviderKind::LibreSpeed => ag.get(&ping_url).set("User-Agent", USER_AGENT_BROWSER),
                    ProviderKind::StaticHttp => ag.head(&ping_url).set("User-Agent", USER_AGENT_BROWSER),
                };
                if let Ok(resp) = req.call() {
                    let _ = std::io::copy(&mut resp.into_reader(), &mut std::io::sink());
                    let ms = t0.elapsed().as_secs_f64() * 1000.0;
                    let elapsed = start_t0.elapsed().as_secs_f64();
                    let med = {
                        let mut guard = samples_bg.lock().unwrap();
                        guard.push((elapsed, ms));
                        compute_loaded_stats(&guard, 1.2)
                            .map(|s| s.median_ms)
                            .unwrap_or(ms)
                    };
                    let mut st = runner.state.lock().unwrap();
                    if is_download {
                        st.down_latency_val = format!("{med:.1}");
                    } else {
                        st.up_latency_val = format!("{med:.1}");
                    }
                }
                // Sleep in short slices so stop_flag reacts promptly when transfer ends.
                for _ in 0..slices {
                    if stop_bg.load(Ordering::Relaxed) || runner.is_cancelled() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            done_bg.store(true, Ordering::Relaxed);
        });
        Self {
            stop_flag,
            done_flag,
            samples,
            handle: Some(handle),
        }
    }

    fn stop_and_stats(mut self) -> Option<LoadedLatencyStats> {
        self.stop_flag.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_millis(350);
        while !self.done_flag.load(Ordering::Relaxed) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        if let Some(h) = self.handle.take() {
            if h.is_finished() {
                let _ = h.join();
            }
        }
        let guard = self.samples.lock().unwrap();
        compute_loaded_stats(&guard, 1.2)
    }
}

/// Parse default gateway IP from macOS `route -n get default` output.
pub fn parse_macos_gateway(output: &str) -> Option<String> {
    for line in output.lines() {
        if let Some(rest) = line.trim().strip_prefix("gateway:") {
            let gw = rest.trim();
            if !gw.is_empty() && gw.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == ':')
            {
                return Some(gw.to_string());
            }
        }
    }
    None
}

/// Parse default IPv4 gateway from Linux `/proc/net/route` content.
pub fn parse_linux_proc_route_gateway(content: &str) -> Option<String> {
    for line in content.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 4 && parts[1] == "00000000" {
            if let (Ok(flags), Ok(gw_hex)) = (
                u32::from_str_radix(parts[3], 16),
                u32::from_str_radix(parts[2], 16),
            ) {
                if flags & 2 != 0 && gw_hex != 0 {
                    let b = gw_hex.to_le_bytes();
                    return Some(format!("{}.{}.{}.{}", b[0], b[1], b[2], b[3]));
                }
            }
        }
    }
    None
}

/// Parse a single RTT (ms) from macOS, Linux, or Windows `ping` output.
pub fn parse_ping_rtt_ms(output: &str) -> Option<f64> {
    let low = output.to_lowercase();
    for marker in ["time=", "time<"] {
        if let Some(idx) = low.find(marker) {
            let rest = &low[idx + marker.len()..];
            let num_str: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if let Ok(val) = num_str.parse::<f64>() {
                if val.is_finite() && val >= 0.0 {
                    return Some(val);
                }
            }
        }
    }
    None
}

fn detect_default_gateway() -> Option<String> {
    if cfg!(target_os = "macos") || cfg!(target_os = "freebsd") {
        let out = Command::new("route")
            .args(["-n", "get", "default"])
            .output()
            .ok()?;
        parse_macos_gateway(&String::from_utf8_lossy(&out.stdout))
    } else if cfg!(target_os = "linux") {
        let content = std::fs::read_to_string("/proc/net/route").ok()?;
        parse_linux_proc_route_gateway(&content)
    } else if cfg!(target_os = "windows") {
        let out = Command::new("route")
            .args(["print", "0.0.0.0"])
            .output()
            .ok()?;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 3 && cols[0] == "0.0.0.0" && cols[1] == "0.0.0.0" {
                let gw = cols[2];
                if gw.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    return Some(gw.to_string());
                }
            }
        }
        None
    } else {
        None
    }
}

fn ping_single_rtt_ms(host: &str, timeout_ms: u32) -> Option<f64> {
    let out = if cfg!(target_os = "windows") {
        Command::new("ping")
            .args(["-n", "1", "-w", &timeout_ms.to_string(), host])
            .output()
            .ok()?
    } else {
        let wait_val = if cfg!(target_os = "macos") || cfg!(target_os = "freebsd") {
            timeout_ms.to_string()
        } else {
            ((timeout_ms / 1000).max(1)).to_string()
        };
        Command::new("ping")
            .args(["-n", "-c", "1", "-W", &wait_val, host])
            .output()
            .ok()?
    };
    parse_ping_rtt_ms(&String::from_utf8_lossy(&out.stdout))
}

struct GatewayProbe {
    stop_flag: Arc<AtomicBool>,
    done_flag: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f64>>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl GatewayProbe {
    fn start(gateway_ip: &str, runner: SpeedTestRunner) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let done_flag = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let stop_bg = stop_flag.clone();
        let done_bg = done_flag.clone();
        let samples_bg = samples.clone();
        let gw = gateway_ip.to_string();
        let handle = std::thread::spawn(move || {
            while !stop_bg.load(Ordering::Relaxed) && !runner.is_cancelled() {
                if let Some(ms) = ping_single_rtt_ms(&gw, 500) {
                    samples_bg.lock().unwrap().push(ms);
                }
                for _ in 0..4 {
                    if stop_bg.load(Ordering::Relaxed) || runner.is_cancelled() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            done_bg.store(true, Ordering::Relaxed);
        });
        Self {
            stop_flag,
            done_flag,
            samples,
            handle: Some(handle),
        }
    }

    fn stop_and_median(mut self) -> Option<f64> {
        self.stop_flag.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + Duration::from_millis(350);
        while !self.done_flag.load(Ordering::Relaxed) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        if let Some(h) = self.handle.take() {
            if h.is_finished() {
                let _ = h.join();
            }
        }
        let mut guard = self.samples.lock().unwrap();
        if guard.is_empty() {
            return None;
        }
        guard.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        Some(guard[guard.len() / 2])
    }
}
