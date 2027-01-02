//! macOS: the page runs inside the panel, in a WKWebView set up here, shown through gpui's own
//! `NativeView`. Its scripts run in WebKit's web content process, which is the sandbox. gpui hides
//! the view when it is not painted, covers it with what is painted after it, and knows when it has
//! the keyboard; Escape is kept for Murdock whatever the page does with it.
//!
//! Every wall is set here rather than left to a wrapper:
//! - served from memory under its own scheme, with the page's policy as a header too;
//! - until "Load remote content" every request goes to a proxy that is not there (macOS 14 and
//!   later, looked up at run time so the app still starts on 13);
//! - WebRTC, which sends UDP no proxy carries, is switched off, and a page runs only once WebKit
//!   says it is; a script also removes it from each page it loads into. DNS prefetching and link
//!   auditing are off where WebKit lets them be switched;
//! - no new windows, downloads, navigation away, permissions, file pickers or context menu, and
//!   nothing persists: each run has a store of its own in memory.

use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use anyhow::{Context as _, Result, bail};
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, AsyncApp, Focusable as _, IntoElement as _,
    NativeView, Window,
};
use image::RgbaImage;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, ProtocolObject};
use objc2::{
    AllocAnyThread as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventModifierFlags, NSImage, NSMenu,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSHTTPURLResponse, NSObjectProtocol, NSOperatingSystemVersion,
    NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURL, NSURLRequest,
};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy,
    WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKPermissionDecision,
    WKSecurityOrigin, WKSnapshotConfiguration, WKUIDelegate, WKURLSchemeHandler, WKURLSchemeTask,
    WKUserScript, WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
    WKWindowFeatures,
};

use super::still::{self, Draw};
use super::{READY_WITHIN, policy, scheme, with_policy};
use crate::app::detail::artifacts::Zoom;
use crate::off::Off as _;

/// How far WebKit's own pinch zooms in: the keys stop there too.
const MOST: f64 = 3.;

/// What WebKit tells the page's delegates, read by the panel.
#[derive(Default)]
struct Signals {
    /// The page's content is committed: it shows, whatever it still loads.
    shown: Cell<bool>,
    ended: RefCell<Option<String>>,
}

/// A page running in the panel. Dropped, gpui takes its view out of the window and WebKit ends its
/// process.
pub(in crate::app) struct Page {
    native: NativeView,
    since: Instant,
    /// Whether the page has dark colours, as far as its text says.
    has_dark: bool,
    walled: Walled,
}

/// A page's view with every wall around it: for the panel, and for the picture on its tile.
struct Walled {
    signals: Rc<Signals>,
    /// Whether every request goes to the proxy that is not there, or why not.
    cut_off: Result<(), NoProxy>,
    // The view holds its delegates weakly.
    view: Retained<PageView>,
    _navigation: Retained<Navigation>,
    _ui: Retained<Ui>,
}

impl Walled {
    /// Every wall is up before the page is asked for. A `quiet` one plays nothing by itself.
    fn new(html: &str, remote: bool, dark: bool, quiet: bool, frame: NSRect) -> Result<Walled> {
        let mtm = MainThreadMarker::new().context("the page is made on the window's thread")?;
        let scheme = scheme();
        let start = format!("{scheme}://page/");
        let signals = Rc::new(Signals::default());
        // SAFETY: AppKit and WebKit calls on the main thread, on objects made here.
        unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            let store = WKWebsiteDataStore::nonPersistentDataStore(mtm);
            let cut_off = if remote { Err(NoProxy::Remote) } else { send_nowhere(&store) };
            if let Err(NoProxy::Missing(why)) = cut_off {
                tracing::warn!(target: "murdock::ui", "the page's network could not be shut off: {why}");
            }
            config.setWebsiteDataStore(&store);
            if quiet {
                config
                    .setMediaTypesRequiringUserActionForPlayback(objc2_web_kit::WKAudiovisualMediaTypes::All);
            }
            let served = Served { body: with_policy(html, remote).into_bytes(), policy: policy(remote) };
            let handler: Retained<Scheme> = msg_send![super(mtm.alloc::<Scheme>().set_ivars(served)), init];
            config.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*handler)),
                &NSString::from_str(&scheme),
            );
            let prefs = config.preferences();
            prefs.setJavaScriptCanOpenWindowsAutomatically(false);
            // Private switches, set only where this WebKit has them: an unknown one would end the app.
            // WebRTC must be off, read back, or the page does not run: its UDP passes any proxy,
            // and the script below does not reach a frame's first empty document.
            let rtc_off = prefs.respondsToSelector(sel!(_setPeerConnectionEnabled:))
                && prefs.respondsToSelector(sel!(_peerConnectionEnabled))
                && {
                    let _: () = msg_send![&*prefs, _setPeerConnectionEnabled: false];
                    let on: bool = msg_send![&*prefs, _peerConnectionEnabled];
                    !on
                };
            if !rtc_off {
                bail!(
                    "this macOS does not let WebRTC be switched off, which would let the page reach other sites"
                );
            }
            if prefs.respondsToSelector(sel!(_setDNSPrefetchingEnabled:)) {
                let _: () = msg_send![&*prefs, _setDNSPrefetchingEnabled: false];
            }
            if prefs.respondsToSelector(sel!(_setHyperlinkAuditingEnabled:)) {
                let _: () = msg_send![&*prefs, _setHyperlinkAuditingEnabled: false];
            }
            let no_rtc = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
                WKUserScript::alloc(mtm),
                &NSString::from_str(NO_WEBRTC),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
            );
            config.userContentController().addUserScript(&no_rtc);

            let view: Retained<PageView> =
                msg_send![mtm.alloc::<PageView>(), initWithFrame: frame, configuration: &*config];
            let navigation: Retained<Navigation> = msg_send![
                super(
                    mtm.alloc::<Navigation>()
                        .set_ivars(Watch { ours: start.clone(), signals: signals.clone() })
                ),
                init
            ];
            let ui: Retained<Ui> = msg_send![super(mtm.alloc::<Ui>().set_ivars(())), init];
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*navigation)));
            view.setUIDelegate(Some(ProtocolObject::from_ref(&*ui)));
            view.be_dark(dark);
            let url = NSURL::URLWithString(&NSString::from_str(&start)).context("the page's address")?;
            view.loadRequest(&NSURLRequest::requestWithURL(&url));
            Ok(Walled { signals, cut_off, view, _navigation: navigation, _ui: ui })
        }
    }

    /// Have WebKit paint the page as it is, and hand the picture over as a TIFF.
    fn photograph(&self, says: async_channel::Sender<Vec<u8>>) {
        let done = block2::RcBlock::new(move |picture: *mut NSImage, _: *mut NSError| {
            // SAFETY: WebKit's picture, or null, there until this returns.
            let tiff = unsafe { picture.as_ref() }.and_then(|picture| picture.TIFFRepresentation());
            // Closed, where there is none, says so.
            match tiff {
                Some(tiff) => drop(says.try_send(tiff.to_vec())),
                None => drop(says.close()),
            }
        });
        // SAFETY: a live view on the main thread. WebKit copies the block.
        unsafe {
            let how = WKSnapshotConfiguration::new(self.view.mtm());
            // What was drawn stands already, and a window nobody sees has no next update of the screen.
            how.setAfterScreenUpdates(false);
            self.view.takeSnapshotWithConfiguration_completionHandler(Some(&how), &done);
        }
    }
}

/// A page outside the edges of the app's window, taken out again when dropped.
struct Beside(Walled);

impl Beside {
    fn new(html: &str, dark: bool) -> Result<Beside> {
        let mtm = MainThreadMarker::new().context("the page is made on the window's thread")?;
        let windows = NSApplication::sharedApplication(mtm).windows();
        let window = windows.iter().find(|w| w.isVisible()).context("no window to draw a page for")?;
        let content = window.contentView().context("the window has no content")?;
        let size = NSSize::new(still::W.into(), still::H.into());
        let at = NSPoint::new(-2. * size.width, -2. * size.height);
        let walled = Walled::new(html, false, dark, true, NSRect::new(at, size))?;
        // Nobody asked for this page, and macOS 13 would let it be known that it was drawn.
        anyhow::ensure!(walled.cut_off.is_ok(), "the network cannot be shut off for a page nobody opened");
        content.addSubview(&walled.view);
        Ok(Beside(walled))
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        self.0.view.removeFromSuperview();
    }
}

/// The picture in `tiff`, at the size every page's is kept in, whatever the screen's pixels are.
fn pixels(tiff: &[u8]) -> Option<RgbaImage> {
    let picture = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(tiff))?;
    // SAFETY: no property is given.
    let png = unsafe {
        picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    let picture = image::load_from_memory_with_format(&png.to_vec(), image::ImageFormat::Png).ok()?;
    let to = image::imageops::FilterType::Triangle;
    Some(match (picture.width(), picture.height()) {
        (still::W, still::H) => picture.into_rgba8(),
        _ => image::imageops::resize(&picture.into_rgba8(), still::W, still::H, to),
    })
}

impl Page {
    pub(in crate::app) const STARTING: &str = "Starting the page…";

    /// Nothing to start ahead: the view is made in the window, and draws on the graphics card.
    pub(in crate::app) fn launch(
        _title: String,
        html: String,
        remote: bool,
        _card: bool,
        _room: (gpui::Size<gpui::Pixels>, f32),
        dark: bool,
        _stop: &AtomicBool,
    ) -> Result<(String, bool, bool)> {
        Ok((html, remote, dark))
    }

    pub(in crate::app) fn open(
        (html, remote, dark): (String, bool, bool),
        window: &mut Window,
        cx: &mut App,
    ) -> Result<Page> {
        Self::start(&html, remote, dark, window, cx)
    }

    /// The page itself, where it runs inside the panel.
    pub(in crate::app) fn inside(&self) -> Option<AnyElement> {
        Some(self.native.clone().into_any_element())
    }

    /// Whether the panel shows it now: gpui hides a view that is not painted.
    pub(in crate::app) fn show(&self, _on: bool, _cx: &mut App) {}

    /// Tell it whether the window is dark now, which a page may ask.
    pub(in crate::app) fn look(&mut self, dark: bool, cx: &mut App) {
        self.walled.view.be_dark(dark);
        self.native.set_background(behind(dark && self.has_dark), cx);
    }

    /// Make the page's view in `window`. It shows once committed (`shows`); `news` says when it stops.
    fn start(html: &str, remote: bool, dark: bool, window: &mut Window, cx: &mut App) -> Result<Page> {
        let walled = Walled::new(html, remote, dark, false, NSRect::ZERO)?;
        // Two fingers, or two taps of two, zoom it as in Safari. Every page has a view of its own, so the next
        // one is not zoomed.
        // SAFETY: the live view of `Walled`, on the main thread.
        let native = unsafe {
            walled.view.setAllowsMagnification(true);
            NativeView::new(NonNull::from(&*walled.view).cast::<c_void>(), window, cx)?
        };
        native.reserve_action::<crate::Back>();
        let has_dark = html.contains("color-scheme");
        native.set_background(behind(dark && has_dark), cx);
        Ok(Page { native, since: Instant::now(), has_dark, walled })
    }

    /// A picture of the page for its tile: the page in the same view behind the same walls, beside what the window
    /// shows, where it has a screen to draw for and nobody sees or presses it.
    pub(in crate::app) async fn still(
        draw: Draw,
        _card: bool,
        window: AnyWindowHandle,
        cx: &mut AsyncApp,
    ) -> Result<RgbaImage, String> {
        let Draw { html, dark, .. } = draw;
        let beside = cx
            .update_window(window, |_, _, _| Beside::new(&html, dark))
            .and_then(|made| made)
            .map_err(|e| format!("{e:#}"))?;
        let started = Instant::now();
        let mut loaded = None::<Instant>;
        loop {
            cx.background_executor().timer(Duration::from_millis(50)).await;
            if let Some(why) = beside.0.signals.ended.borrow_mut().take() {
                return Err(why);
            }
            // SAFETY: the view of `Walled`, on the main thread, where this future runs.
            let loads = unsafe { beside.0.view.isLoading() };
            if beside.0.signals.shown.get() && (!loads || started.elapsed() > still::SHOWS_WITHIN) {
                loaded.get_or_insert_with(Instant::now);
            } else if started.elapsed() > still::SHOWS_WITHIN {
                return Err("the page did not show in time".into());
            }
            // WebKit does not say when a page stands still: its scripts and moves have this long.
            if loaded.is_some_and(|at| at.elapsed() > still::STILL * 3) {
                break;
            }
        }
        let (says, said) = async_channel::bounded::<Vec<u8>>(1);
        beside.0.photograph(says);
        let asked = Instant::now();
        while said.is_empty() && !said.is_closed() && asked.elapsed() < still::AT_LAST {
            cx.background_executor().timer(Duration::from_millis(10)).await;
        }
        let taken = said.try_recv().ok();
        drop(beside);
        let tiff = taken.ok_or("WebKit gave no picture of it")?;
        cx.background_executor()
            .off(move || pixels(&tiff))
            .await
            .ok_or_else(|| "WebKit's picture of it cannot be read".into())
    }

    /// Whether the page shows: until then the panel says it is starting.
    pub(in crate::app) fn shows(&self) -> bool {
        self.walled.signals.shown.get()
    }

    pub(in crate::app) fn zooms(&self) -> bool {
        self.shows()
    }

    pub(in crate::app) fn zoom(&self, to: Zoom) {
        self.walled.view.zoom(to);
    }

    /// WebKit goes on by itself when the graphics card does not.
    pub(in crate::app) fn card_lost(&self) -> bool {
        false
    }

    /// Whether the page has the keyboard: then only Escape is Murdock's.
    pub(in crate::app) fn has_keyboard(&self, window: &Window, cx: &App) -> bool {
        self.native.focus_handle(cx).is_focused(window)
    }

    /// What the panel says while it runs: what is enforced, no more. Nothing where other sites are kept out.
    pub(in crate::app) fn runs(&self, remote: bool) -> Option<String> {
        let says = match (remote, &self.walled.cut_off) {
            (true, _) | (_, Err(NoProxy::Remote)) => "The page runs with what other sites serve it.",
            (false, Ok(())) => return None,
            (false, Err(NoProxy::Older)) => {
                "The page runs with other sites kept out by its policy alone, as macOS 13 allows."
            }
            (false, Err(NoProxy::Missing(_))) => {
                "The page runs with other sites kept out by its policy alone: the network could not be shut off."
            }
        };
        Some(says.into())
    }

    /// Why the page stopped, once it has: its process ended, it did not load, or it did not show
    /// in time.
    pub(in crate::app) fn news(&mut self) -> Option<String> {
        if let Some(why) = self.walled.signals.ended.borrow_mut().take() {
            return Some(why);
        }
        (!self.shows() && self.since.elapsed() > READY_WITHIN)
            .then(|| format!("the page did not show within {} s", READY_WITHIN.as_secs()))
    }
}

/// What shows for a frame or two where the page comes or its size changes: near what WebKit draws under it.
fn behind(dark: bool) -> gpui::Hsla {
    if dark { gpui::rgb(0x1e1e1e).into() } else { gpui::white() }
}

/// A second layer behind the switch: removed from each page it loads into, before the page's own
/// scripts run, and kept out. WebKit does not run it in a frame's first empty document.
const NO_WEBRTC: &str = r#"(() => {
  for (const name of ["RTCPeerConnection", "webkitRTCPeerConnection", "RTCDataChannel", "RTCIceCandidate",
                      "RTCSessionDescription", "RTCRtpSender", "RTCRtpReceiver", "RTCRtpTransceiver",
                      "WebTransport"]) {
    try { Object.defineProperty(window, name, { value: undefined, writable: false, configurable: false }); } catch (e) {}
  }
})();"#;

/// Point every request of `store` at a proxy that is not there. WebKit takes a proxy from macOS 14
/// on, and Network.framework's proxy functions are new in 14 too, so they are looked up at run
/// time: linked, they would stop the app from starting on 13.
fn send_nowhere(store: &WKWebsiteDataStore) -> Result<(), NoProxy> {
    let fourteen = NSOperatingSystemVersion { majorVersion: 14, minorVersion: 0, patchVersion: 0 };
    if !NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(fourteen) {
        return Err(NoProxy::Older);
    }
    if !store.respondsToSelector(sel!(setProxyConfigurations:)) {
        return Err(NoProxy::Missing("WebKit takes no proxy"));
    }
    type Host = unsafe extern "C" fn(*const c_char, *const c_char) -> *mut AnyObject;
    type Proxy = unsafe extern "C" fn(*mut AnyObject, *mut AnyObject) -> *mut AnyObject;
    let (Some(host), Some(proxy)) =
        (network(c"nw_endpoint_create_host"), network(c"nw_proxy_config_create_http_connect"))
    else {
        return Err(NoProxy::Missing("Network.framework has no proxy functions"));
    };
    // SAFETY: the two are Network.framework's, with these C signatures; each returns an object we own.
    unsafe {
        let (host, proxy) = (
            std::mem::transmute::<*mut c_void, Host>(host),
            std::mem::transmute::<*mut c_void, Proxy>(proxy),
        );
        let Some(endpoint) =
            Retained::from_raw(host(c"127.0.0.1".as_ptr(), c"9".as_ptr()).cast::<NSObject>())
        else {
            return Err(NoProxy::Missing("no address for the proxy"));
        };
        let Some(config) = Retained::from_raw(
            proxy(Retained::as_ptr(&endpoint).cast_mut().cast(), std::ptr::null_mut()).cast::<NSObject>(),
        ) else {
            return Err(NoProxy::Missing("no proxy was made"));
        };
        let list = NSArray::from_retained_slice(&[config]);
        let _: () = msg_send![store, setProxyConfigurations: &*list];
    }
    Ok(())
}

/// Why a page's requests are not sent nowhere.
#[derive(Clone, Copy)]
enum NoProxy {
    /// Asked for: Load remote content.
    Remote,
    /// macOS 13, whose WebKit takes no proxy.
    Older,
    /// macOS 14 or later, and still it could not be set: a lock that broke.
    Missing(&'static str),
}

/// A function of Network.framework, if this macOS has it.
fn network(name: &CStr) -> Option<*mut c_void> {
    unsafe extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
    const RTLD_LAZY: i32 = 1;
    // SAFETY: dlopen and dlsym take NUL-terminated strings; the framework stays loaded.
    unsafe {
        let framework = dlopen(c"/System/Library/Frameworks/Network.framework/Network".as_ptr(), RTLD_LAZY);
        let found = (!framework.is_null()).then(|| dlsym(framework, name.as_ptr()))?;
        (!found.is_null()).then_some(found)
    }
}

struct Served {
    body: Vec<u8>,
    policy: String,
}

define_class!(
    /// Serves the page from memory under its scheme.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Served]
    #[name = "ArtifactPageScheme"]
    struct Scheme;

    unsafe impl NSObjectProtocol for Scheme {}

    unsafe impl WKURLSchemeHandler for Scheme {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start_task(&self, _web_view: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            let served = self.ivars();
            // SAFETY: WebKit hands a live task on the main thread.
            unsafe {
                let Some(url) = task.request().URL() else { return };
                let headers = NSDictionary::from_slices(
                    &[&*NSString::from_str("Content-Type"), &*NSString::from_str("Content-Security-Policy")],
                    &[&*NSString::from_str("text/html; charset=utf-8"), &*NSString::from_str(&served.policy)],
                );
                let Some(response) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
                    NSHTTPURLResponse::alloc(),
                    &url,
                    200,
                    Some(&NSString::from_str("HTTP/1.1")),
                    Some(&headers),
                ) else {
                    return;
                };
                task.didReceiveResponse(&response);
                task.didReceiveData(&NSData::with_bytes(&served.body));
                task.didFinish();
            }
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop_task(&self, _web_view: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }
);

struct Watch {
    ours: String,
    signals: Rc<Signals>,
}

define_class!(
    /// Keeps the page on its own address, refuses downloads, and says when it shows and stops.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Watch]
    #[name = "ArtifactPageNavigation"]
    struct Navigation;

    unsafe impl NSObjectProtocol for Navigation {}

    unsafe impl WKNavigationDelegate for Navigation {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_action(
            &self,
            _web_view: &WKWebView,
            action: &WKNavigationAction,
            decide: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SAFETY: a live action on the main thread.
            let to = unsafe { action.request().URL().and_then(|u| u.absoluteString()) };
            let ours = to.is_some_and(|u| u.to_string().starts_with(&self.ivars().ours));
            decide.call((if ours {
                WKNavigationActionPolicy::Allow
            } else {
                WKNavigationActionPolicy::Cancel
            },));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response(
            &self,
            _web_view: &WKWebView,
            response: &WKNavigationResponse,
            decide: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            // What the page cannot show would be a download.
            // SAFETY: a live response on the main thread.
            let shown = unsafe { response.canShowMIMEType() };
            decide.call((if shown {
                WKNavigationResponsePolicy::Allow
            } else {
                WKNavigationResponsePolicy::Cancel
            },));
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn committed(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>) {
            self.ivars().signals.shown.set(true);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed(&self, _web_view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            // Once the page shows, a failure is a refused navigation away from it.
            let signals = &self.ivars().signals;
            if !signals.shown.get() {
                *signals.ended.borrow_mut() =
                    Some(format!("the page did not load: {}", error.localizedDescription()));
            }
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_ended(&self, _web_view: &WKWebView) {
            *self.ivars().signals.ended.borrow_mut() = Some("the page's process ended".into());
        }
    }
);

define_class!(
    /// Refuses new windows, cameras and microphones, and file pickers.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ArtifactPageUi"]
    struct Ui;

    unsafe impl NSObjectProtocol for Ui {}

    unsafe impl WKUIDelegate for Ui {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(
            &self,
            _web_view: &WKWebView,
            _configuration: &WKWebViewConfiguration,
            _action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn capture(
            &self,
            _web_view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            _kind: WKMediaCaptureType,
            decide: &block2::DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decide.call((WKPermissionDecision::Deny,));
        }
    }
);

define_class!(
    /// The web view, with the editing keys a window's Edit menu would send, and no context menu.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ArtifactPageView"]
    struct PageView;

    impl PageView {
        /// gpui offers the view a key equivalent only while it has the keyboard. Murdock has no
        /// Edit menu, so ⌘C, ⌘V, ⌘X and ⌘A are sent to the page here.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> Bool {
            let held = event.modifierFlags()
                & (NSEventModifierFlags::Command
                    | NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Control);
            let key = event.charactersIgnoringModifiers().map(|k| k.to_string());
            let shift = NSEventModifierFlags::Shift;
            let zoom = match key.as_deref().filter(|_| held & !shift == NSEventModifierFlags::Command) {
                Some("=" | "+") => Some(Zoom::IN),
                Some("-") => Some(Zoom::OUT),
                Some("0") => Some(Zoom::Fit),
                _ => None,
            };
            if let Some(zoom) = zoom {
                self.zoom(zoom);
                return Bool::YES;
            }
            if held == NSEventModifierFlags::Command {
                let none: Option<&AnyObject> = None;
                // SAFETY: WKWebView answers these editing actions.
                unsafe {
                    match key.as_deref() {
                        Some("c") => msg_send![self, copy: none],
                        Some("v") => msg_send![self, paste: none],
                        Some("x") => msg_send![self, cut: none],
                        Some("a") => msg_send![self, selectAll: none],
                        _ => return msg_send![super(self), performKeyEquivalent: event],
                    }
                }
                return Bool::YES;
            }
            // SAFETY: the superclass's own answer.
            unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        /// Its items (reload, open a link, download a picture) would step past the page's walls.
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, _event: &NSEvent) {
            menu.removeAllItems();
        }
    }
);

impl PageView {
    /// Its appearance is the window's theme, whatever the system's is: WebKit answers a page by it.
    fn be_dark(&self, dark: bool) {
        // SAFETY: AppKit's own names, there since macOS 10.14.
        let name = unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } };
        self.setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    fn zoom(&self, to: Zoom) {
        // SAFETY: WKWebView's own, on the main thread, where a view lives.
        unsafe {
            let to = match to {
                Zoom::By(by) => (self.magnification() * f64::from(by)).clamp(1., MOST),
                Zoom::Fit => 1.,
            };
            let size = self.bounds().size;
            self.setMagnification_centeredAtPoint(to, NSPoint::new(size.width / 2., size.height / 2.));
        }
    }
}
