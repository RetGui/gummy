use std::collections::VecDeque;
use std::fs;
use std::io::Cursor;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};
use thirtyfour::common::capabilities::chromium::ChromiumLikeCapabilities;
use thirtyfour::manager::BrowserKind;
use thirtyfour::{DesiredCapabilities, WebDriver};
use tiny_http::{Header, Method, Response, Server, StatusCode};
use tokio::runtime::{Builder, Runtime};
use url::Url;
use vello_cpu::Pixmap;

use crate::{AhemFont, VIEWPORT_HEIGHT, VIEWPORT_WIDTH, skip};

const REFERENCE_READY_TIMEOUT_MS: usize = 10_000;
const REFERENCE_CACHE_BYTES: usize = 16 * 1024 * 1024;
const REFERENCE_CACHE_ENTRIES: usize = 512;
const AHEM_FONT_ROUTE: &str = "__gummy__/Ahem.ttf";
const FONT_STYLE_OVERRIDE_SCRIPT: &str = r#"
    const namespace = document.documentElement.namespaceURI;
    const style = namespace === 'http://www.w3.org/1999/xhtml'
        ? document.createElement('style')
        : document.createElementNS(namespace, 'style');
    style.textContent = `
        @layer gummy-font-style-override {
            *, *::before, *::after {
                font-style: normal !important;
                font-weight: 400 !important;
                font-synthesis: none !important;
            }
        }
    `;
    const parent = document.head || document.documentElement;
    parent.insertBefore(style, parent.firstChild);
"#;
const AHEM_OVERRIDE_SCRIPT: &str = r#"
    const namespace = document.documentElement.namespaceURI;
    const style = namespace === 'http://www.w3.org/1999/xhtml'
        ? document.createElement('style')
        : document.createElementNS(namespace, 'style');
    style.textContent = `
        @font-face {
            font-family: "Gummy Ahem";
            src: url("/__gummy__/Ahem.ttf") format("truetype");
        }
        @layer gummy-ahem-override {
            *, *::before, *::after {
                font-family: "Gummy Ahem" !important;
            }
        }
    `;
    const parent = document.head || document.documentElement;
    parent.insertBefore(style, parent.firstChild);
"#;
const BORDER_STYLE_OVERRIDE_SCRIPT: &str = r#"
    const done = arguments[arguments.length - 1];
    const applyBorderOverrides = () => {
        const namespace = document.documentElement.namespaceURI;
        const style = namespace === 'http://www.w3.org/1999/xhtml'
            ? document.createElement('style')
            : document.createElementNS(namespace, 'style');
        style.textContent = `
            @layer gummy-border-style-override {
                *, *::before, *::after {
                    border-image: none !important;
                    border-radius: 0 !important;
                    border-shape: none !important;
                    corner-shape: round !important;
                }
            }
        `;
        const parent = document.head || document.documentElement;
        parent.insertBefore(style, parent.firstChild);

        const sides = ['top', 'right', 'bottom', 'left'];
        for (const element of document.querySelectorAll('*')) {
            const computed = getComputedStyle(element);
            const visibleSides = sides.filter(side => {
                const borderStyle = computed.getPropertyValue(`border-${side}-style`);
                return borderStyle !== 'none' && borderStyle !== 'hidden';
            });

            element.style.setProperty('border-image', 'none', 'important');
            element.style.setProperty('border-radius', '0', 'important');
            element.style.setProperty('border-shape', 'none', 'important');
            element.style.setProperty('corner-shape', 'round', 'important');
            for (const side of visibleSides) {
                element.style.setProperty(`border-${side}-style`, 'solid', 'important');
            }
        }

        requestAnimationFrame(() => requestAnimationFrame(() => done()));
    };

    if (document.readyState === 'complete') {
        applyBorderOverrides();
    } else {
        window.addEventListener('load', applyBorderOverrides, { once: true });
    }
"#;

pub struct ChromeReferenceRenderer {
    sessions: Mutex<Vec<ChromeSession>>,
    session_available: Condvar,
    cache: Mutex<ReferenceCache>,
    _server: WptHttpServer,
    browser_font: bool,
}

impl ChromeReferenceRenderer {
    pub fn start(wpt_dir: &Path, ahem_font: &AhemFont, browser_font: bool, workers: NonZeroUsize) -> Result<Self> {
        let forced_ahem = (!browser_font).then(|| ahem_font.forced_data()).transpose()?;
        let original_ahem = browser_font.then(|| ahem_font.original_data());
        let server = WptHttpServer::start(wpt_dir, forced_ahem, original_ahem)?;
        let sessions = (1..=workers.get())
            .map(|worker| {
                ChromeSession::start(browser_font).with_context(|| format!("failed to start Chrome worker {worker}"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            sessions: Mutex::new(sessions),
            session_available: Condvar::new(),
            cache: Mutex::new(ReferenceCache::default()),
            _server: server,
            browser_font,
        })
    }

    pub fn browser_font(&self) -> bool {
        self.browser_font
    }

    pub fn screenshot(&self, path: &Path) -> Result<Vec<u8>> {
        let url = self._server.url_for(path)?;
        let cached = self.cached_screenshot(&url)?;
        let png = match cached {
            Some(png) => png,
            None => self.capture_screenshot(url, path)?,
        };
        screenshot_rgba(&png, path)
    }

    fn cached_screenshot(&self, url: &Url) -> Result<Option<Arc<[u8]>>> {
        Ok(self.cache.lock().map_err(|_| anyhow!("Chrome reference cache lock was poisoned"))?.get(url))
    }

    fn capture_screenshot(&self, url: Url, path: &Path) -> Result<Arc<[u8]>> {
        let lock_error = |_| anyhow!("Chrome worker pool lock was poisoned");
        let idle = self.sessions.lock().map_err(lock_error)?;
        let mut idle = self.session_available.wait_while(idle, |idle| idle.is_empty()).map_err(lock_error)?;
        let mut session = idle.pop().expect("a Chrome worker is available");
        drop(idle);

        // A reference might have been captured while this worker was waiting for a session.
        let result = self.capture_if_uncached(&mut session, url, path);

        self.sessions.lock().map_err(lock_error)?.push(session);
        self.session_available.notify_one();
        result
    }

    fn capture_if_uncached(&self, session: &mut ChromeSession, url: Url, path: &Path) -> Result<Arc<[u8]>> {
        if let Some(png) = self.cached_screenshot(&url)? {
            return Ok(png);
        }
        let png: Arc<[u8]> = session
            .screenshot(&url, self.browser_font)
            .with_context(|| format!("failed to capture Chrome screenshot of {}", path.display()))?
            .into();
        // References that need scripts or other unsupported browser features get a fresh capture.
        if skip::reason_for_reference(path).is_none() {
            self.cache
                .lock()
                .map_err(|_| anyhow!("Chrome reference cache lock was poisoned"))?
                .insert(url, Arc::clone(&png));
        }
        Ok(png)
    }
}

struct ChromeSession {
    client: Option<WebDriver>,
    runtime: Runtime,
}

impl ChromeSession {
    fn start(browser_font: bool) -> Result<Self> {
        let runtime = Builder::new_current_thread().enable_all().build().context("failed to create Tokio runtime")?;
        let client = runtime.block_on(connect_to_chrome(browser_font))?;
        Ok(Self { client: Some(client), runtime })
    }

    fn screenshot(&mut self, url: &Url, browser_font: bool) -> Result<Vec<u8>> {
        let first_error = match self.capture_once(url, browser_font) {
            Ok(png) => return Ok(png),
            Err(error) => error,
        };
        self.capture_once(url, browser_font)
            .with_context(|| format!("Chrome capture failed ({first_error:#}); retry with a fresh session also failed"))
    }

    fn capture_once(&mut self, url: &Url, browser_font: bool) -> Result<Vec<u8>> {
        let client = match &mut self.client {
            Some(client) => client,
            empty => empty.insert(self.runtime.block_on(connect_to_chrome(browser_font))?),
        };
        let result = self.runtime.block_on(capture_reference(client, url.as_str(), browser_font));
        if result.is_err() {
            self.close();
        }
        result
    }

    fn close(&mut self) {
        if let Some(client) = self.client.take() {
            let _ = self.runtime.block_on(client.quit());
        }
    }
}

impl Drop for ChromeSession {
    fn drop(&mut self) {
        self.close();
    }
}

/// Shared cache of compressed screenshots, ordered least to most recently used.
#[derive(Default)]
struct ReferenceCache {
    entries: VecDeque<(Url, Arc<[u8]>)>,
    bytes: usize,
}

impl ReferenceCache {
    fn get(&mut self, url: &Url) -> Option<Arc<[u8]>> {
        let index = self.entries.iter().position(|(key, _)| key == url)?;
        let entry = self.entries.remove(index)?;
        let png = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(png)
    }

    fn insert(&mut self, url: Url, png: Arc<[u8]>) {
        if png.len() > REFERENCE_CACHE_BYTES {
            return;
        }
        if self.get(&url).is_some() {
            return;
        }
        while self.bytes + png.len() > REFERENCE_CACHE_BYTES || self.entries.len() >= REFERENCE_CACHE_ENTRIES {
            let (_, evicted) = self.entries.pop_front().expect("reference cache is empty");
            self.bytes -= evicted.len();
        }
        self.bytes += png.len();
        self.entries.push_back((url, png));
    }
}

async fn connect_to_chrome(browser_font: bool) -> Result<WebDriver> {
    let mut capabilities = DesiredCapabilities::chrome();
    for argument in [
        "--headless=new",
        "--disable-background-networking",
        "--disable-lcd-text",
        "--force-color-profile=srgb",
        "--force-device-scale-factor=1",
        "--no-first-run",
        &format!("--window-size={VIEWPORT_WIDTH},{VIEWPORT_HEIGHT}"),
    ] {
        capabilities.add_arg(argument)?;
    }
    if !browser_font {
        capabilities.add_arg("--enable-blink-features=NoFontAntialiasing")?;
    }
    let client = WebDriver::managed(capabilities)
        .driver_binary(BrowserKind::Chrome, "chromedriver")
        .ready_timeout(Duration::from_secs(10))
        .await
        .context("failed to start ChromeDriver")?;
    if let Err(error) = configure_viewport(&client).await {
        let _ = client.quit().await;
        return Err(error).context("failed to configure Chrome's reference-test viewport");
    }
    Ok(client)
}

async fn configure_viewport(client: &WebDriver) -> Result<()> {
    client.goto("data:text/html,<title>viewport setup</title>").await?;

    for _ in 0..4 {
        let metrics = viewport_metrics(client).await?;
        ensure!(
            (metrics.device_pixel_ratio - 1.0).abs() < f64::EPSILON,
            "Chrome devicePixelRatio is {}; expected 1",
            metrics.device_pixel_ratio
        );
        if metrics.width == VIEWPORT_WIDTH as u64 && metrics.height == VIEWPORT_HEIGHT as u64 {
            return Ok(());
        }

        let outer = client.get_window_rect().await?;
        let target_outer_width = adjusted_outer_dimension(outer.width, metrics.width, VIEWPORT_WIDTH)?;
        let target_outer_height = adjusted_outer_dimension(outer.height, metrics.height, VIEWPORT_HEIGHT)?;
        client.set_window_rect(outer.x, outer.y, target_outer_width, target_outer_height).await?;
    }

    let metrics = viewport_metrics(client).await?;
    bail!(
        "Chrome viewport is {}x{} after resizing; expected {}x{}",
        metrics.width,
        metrics.height,
        VIEWPORT_WIDTH,
        VIEWPORT_HEIGHT
    )
}

fn adjusted_outer_dimension(outer: i64, inner: u64, target: usize) -> Result<u32> {
    let adjusted = outer as i128 + target as i128 - inner as i128;
    u32::try_from(adjusted).context("Chrome reported an invalid window dimension")
}

#[derive(Clone, Copy, Debug)]
struct ViewportMetrics {
    width: u64,
    height: u64,
    device_pixel_ratio: f64,
}

async fn viewport_metrics(client: &WebDriver) -> Result<ViewportMetrics> {
    let (width, height, device_pixel_ratio) = client
        .execute("return [window.innerWidth, window.innerHeight, window.devicePixelRatio]", Vec::new())
        .await?
        .convert()?;
    Ok(ViewportMetrics { width, height, device_pixel_ratio })
}

async fn capture_reference(client: &WebDriver, url: &str, browser_font: bool) -> Result<Vec<u8>> {
    client.goto(url).await?;
    client.execute(FONT_STYLE_OVERRIDE_SCRIPT, Vec::new()).await?;
    if !browser_font {
        client.execute(AHEM_OVERRIDE_SCRIPT, Vec::new()).await?;
    }
    let readiness_script = r#"
                const done = arguments[arguments.length - 1];
                const root = document.documentElement;
                const waitForReftest = new Promise((resolve, reject) => {
                    if (!root.classList.contains('reftest-wait')) {
                        resolve();
                        return;
                    }
                    const observer = new MutationObserver(() => {
                        if (!root.classList.contains('reftest-wait')) {
                            observer.disconnect();
                            resolve();
                        }
                    });
                    observer.observe(root, { attributes: true, attributeFilter: ['class'] });
                    setTimeout(() => {
                        observer.disconnect();
                        reject(new Error('timed out waiting for reftest-wait to be removed'));
                    }, REFERENCE_READY_TIMEOUT_MS);
                });
                waitForReftest
                    .then(() => LOAD_AHEM && document.fonts
                        ? document.fonts.load('16px "Gummy Ahem"')
                        : undefined)
                    .then(() => document.fonts ? document.fonts.ready : undefined)
                    .then(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))))
                    .then(() => done(null), error => done(String(error)));
            "#
    .replace("REFERENCE_READY_TIMEOUT_MS", &REFERENCE_READY_TIMEOUT_MS.to_string())
    .replace("LOAD_AHEM", if browser_font { "false" } else { "true" });
    let ready: Option<String> = client.execute_async(&readiness_script, Vec::new()).await?.convert()?;
    if let Some(error) = ready {
        bail!("Chrome reference did not become ready: {error}");
    }
    client.execute_async(BORDER_STYLE_OVERRIDE_SCRIPT, Vec::new()).await?;
    Ok(client.screenshot_as_png().await?)
}

fn screenshot_rgba(png: &[u8], path: &Path) -> Result<Vec<u8>> {
    let pixmap = Pixmap::from_png(Cursor::new(png))
        .with_context(|| format!("Chrome returned an invalid PNG screenshot for {}", path.display()))?;
    ensure!(
        pixmap.width() as usize == VIEWPORT_WIDTH && pixmap.height() as usize == VIEWPORT_HEIGHT,
        "Chrome screenshot of {} is {}x{}; expected {}x{}",
        path.display(),
        pixmap.width(),
        pixmap.height(),
        VIEWPORT_WIDTH,
        VIEWPORT_HEIGHT
    );
    Ok(pixmap.data_as_u8_slice().to_vec())
}

struct WptHttpServer {
    root: PathBuf,
    address: SocketAddr,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WptHttpServer {
    fn start(root: &Path, forced_ahem: Option<Arc<Vec<u8>>>, original_ahem: Option<Arc<Vec<u8>>>) -> Result<Self> {
        let root =
            fs::canonicalize(root).with_context(|| format!("failed to resolve WPT directory {}", root.display()))?;
        let server =
            Server::http(("127.0.0.1", 0)).map_err(|error| anyhow!("failed to start WPT HTTP server: {error}"))?;
        let address =
            server.server_addr().to_ip().ok_or_else(|| anyhow!("WPT HTTP server did not bind to an IP address"))?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let thread_shutdown = shutdown.clone();
        let thread_root = root.clone();
        let thread =
            thread::spawn(move || serve_wpt(server, &thread_root, &forced_ahem, &original_ahem, &thread_shutdown));
        Ok(Self { root, address, shutdown, thread: Some(thread) })
    }

    fn url_for(&self, path: &Path) -> Result<Url> {
        let path = fs::canonicalize(path).with_context(|| format!("failed to resolve reference {}", path.display()))?;
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return Url::from_file_path(&path)
                .map_err(|()| anyhow!("failed to create a file URL for reference {}", path.display()));
        };

        let mut url = Url::parse(&format!("http://{}/", self.address))?;
        let mut segments = url.path_segments_mut().map_err(|()| anyhow!("failed to build WPT reference URL"))?;
        for component in relative.components() {
            let Component::Normal(component) = component else {
                continue;
            };
            segments.push(
                component.to_str().ok_or_else(|| anyhow!("reference path is not valid UTF-8: {}", path.display()))?,
            );
        }
        drop(segments);
        Ok(url)
    }
}

impl Drop for WptHttpServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve_wpt(
    server: Server,
    root: &Path,
    forced_ahem: &Option<Arc<Vec<u8>>>,
    original_ahem: &Option<Arc<Vec<u8>>>,
    shutdown: &AtomicBool,
) {
    while !shutdown.load(Ordering::Relaxed) {
        match server.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(request)) => respond_with_file(request, root, forced_ahem, original_ahem),
            Ok(None) => {}
            Err(_) => break,
        }
    }
}

fn respond_with_file(
    request: tiny_http::Request,
    root: &Path,
    forced_ahem: &Option<Arc<Vec<u8>>>,
    original_ahem: &Option<Arc<Vec<u8>>>,
) {
    let Some(relative) = request_path(request.url()) else {
        let _ = request.respond(Response::empty(StatusCode(400)));
        return;
    };
    if relative == Path::new(AHEM_FONT_ROUTE) {
        if let Some(ahem_font) = forced_ahem {
            respond_with_data(request, ahem_font, "font/ttf");
        } else {
            let _ = request.respond(Response::empty(StatusCode(404)));
        }
        return;
    }
    if relative == Path::new("fonts/Ahem.ttf")
        && let Some(ahem_font) = original_ahem
    {
        respond_with_data(request, ahem_font, "font/ttf");
        return;
    }
    let path = root.join(relative);
    let Ok(path) = fs::canonicalize(path) else {
        let _ = request.respond(Response::empty(StatusCode(404)));
        return;
    };
    if !path.starts_with(root) || !path.is_file() {
        let _ = request.respond(Response::empty(StatusCode(404)));
        return;
    }

    respond_with_path(request, &path);
}

fn respond_with_data(request: tiny_http::Request, data: &Arc<Vec<u8>>, content_type: &'static str) {
    let content_type = Header::from_bytes("Content-Type", content_type).expect("static content type is valid");
    if request.method() == &Method::Head {
        let _ = request.respond(Response::empty(StatusCode(200)).with_header(content_type));
    } else {
        let _ = request.respond(Response::from_data(data.as_ref().clone()).with_header(content_type));
    }
}

fn respond_with_path(request: tiny_http::Request, path: &Path) {
    let content_type = Header::from_bytes("Content-Type", mime_type(&path)).expect("static content type is valid");
    if request.method() == &Method::Head {
        let _ = request.respond(Response::empty(StatusCode(200)).with_header(content_type));
        return;
    }
    let response = match fs::File::open(&path) {
        Ok(file) => Response::from_file(file).with_header(content_type),
        Err(_) => {
            let _ = request.respond(Response::empty(StatusCode(404)));
            return;
        }
    };
    let _ = request.respond(response);
}

fn request_path(url: &str) -> Option<PathBuf> {
    let path = url.split_once('?').map_or(url, |(path, _)| path).trim_start_matches('/');
    let decoded = percent_decode(path)?;
    let relative = Path::new(&decoded);
    if relative.components().all(|component| matches!(component, Component::Normal(_) | Component::CurDir)) {
        Some(relative.to_path_buf())
    } else {
        None
    }
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_digit(*bytes.get(index + 1)?)?;
            let low = hex_digit(*bytes.get(index + 2)?)?;
            decoded.push(high << 4 | low);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn mime_type(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default().to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "xhtml" | "xht" => "application/xhtml+xml",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Chrome and ChromeDriver"]
    fn recovers_a_lost_chrome_session_during_reference_capture() -> Result<()> {
        let mut session = ChromeSession::start(true)?;
        session.runtime.block_on(session.client.as_ref().unwrap().close_window())?;
        let url = Url::parse("data:text/html,<body style='background:green'>")?;
        let png = session.screenshot(&url, true)?;
        let rgba = screenshot_rgba(&png, Path::new("green reference"))?;
        assert_eq!(&rgba[..4], &[0, 128, 0, 255]);
        Ok(())
    }

    #[test]
    fn reference_cache_reuses_recent_screenshots_and_evicts_oldest() {
        let url = |index| Url::parse(&format!("http://localhost/css/{index}.html")).unwrap();
        let png: Arc<[u8]> = Arc::from([1, 2, 3]);
        let mut cache = ReferenceCache::default();
        for index in 0..REFERENCE_CACHE_ENTRIES {
            cache.insert(url(index), Arc::clone(&png));
        }

        assert!(Arc::ptr_eq(&cache.get(&url(0)).unwrap(), &png));
        cache.insert(url(REFERENCE_CACHE_ENTRIES), Arc::clone(&png));
        assert!(cache.get(&url(1)).is_none());
        assert!(cache.get(&url(0)).is_some());
        assert_eq!(cache.bytes, REFERENCE_CACHE_ENTRIES * png.len());
    }

    #[test]
    fn request_paths_are_decoded_and_confined() {
        assert_eq!(request_path("/css/a%20b/ref.html?ignored=true"), Some(PathBuf::from("css/a b/ref.html")));
        assert_eq!(request_path("/../secret"), None);
        assert_eq!(request_path("/%2e%2e/secret"), None);
        assert_eq!(request_path("/%invalid"), None);
    }
}
