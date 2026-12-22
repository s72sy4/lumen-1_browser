use anyhow::{anyhow, Result};
use glib::translate::ToGlibPtr;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, HSTRING, PCWSTR, PWSTR},
    Win32::{
        Foundation::{E_POINTER, HWND, RECT},
        System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED},
    },
};

extern "C" {
    fn gdk_win32_window_get_handle(window: *mut c_void) -> *mut c_void;
    fn SetForegroundWindow(hwnd: HWND) -> i32;
    fn SetFocus(hwnd: HWND) -> HWND;
    fn GetForegroundWindow() -> HWND;
    fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut u32) -> u32;
    fn GetCurrentThreadId() -> u32;
    fn AttachThreadInput(from: u32, to: u32, attach: i32) -> i32;
    fn GetWindowLongPtrW(hwnd: HWND, index: i32) -> isize;
    fn SetWindowLongPtrW(hwnd: HWND, index: i32, value: isize) -> isize;
    fn SetLayeredWindowAttributes(hwnd: HWND, key: u32, alpha: u8, flags: u32) -> i32;
}

pub fn hwnd_of(widget: &impl IsA<gtk::Widget>) -> Option<HWND> {
    let gdk_window = widget.window()?;
    let raw: *mut gdk::ffi::GdkWindow = gdk_window.to_glib_none().0;
    let raw = raw as *mut c_void;
    let handle = unsafe { gdk_win32_window_get_handle(raw) };
    if handle.is_null() {
        None
    } else {
        Some(HWND(handle as _))
    }
}

pub fn focus_window(widget: &impl IsA<gtk::Widget>) {
    if let Some(hwnd) = hwnd_of(widget) {
        unsafe {
            let foreground = GetForegroundWindow();
            let other = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
            let current = GetCurrentThreadId();
            let attached = other != 0
                && other != current
                && AttachThreadInput(current, other, 1) != 0;
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            if attached {
                AttachThreadInput(current, other, 0);
            }
        }
    }
}

pub fn set_window_opacity(widget: &impl IsA<gtk::Widget>, opacity: f64) {
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_LAYERED: isize = 0x0008_0000;
    const LWA_ALPHA: u32 = 0x0000_0002;

    let Some(hwnd) = hwnd_of(widget) else {
        return;
    };
    let alpha = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if alpha == 255 {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !WS_EX_LAYERED);
        } else {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED);
            SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA);
        }
    }
}

unsafe fn take_pwstr(pwstr: PWSTR) -> String {
    if pwstr.is_null() {
        return String::new();
    }
    let value = pwstr.to_string().unwrap_or_default();
    CoTaskMemFree(Some(pwstr.0 as *const c_void));
    value
}

unsafe fn source_of(webview: &ICoreWebView2) -> String {
    let mut pwstr = PWSTR::null();
    if webview.Source(&mut pwstr).is_err() {
        return String::new();
    }
    take_pwstr(pwstr)
}

unsafe fn title_of(webview: &ICoreWebView2) -> String {
    let mut pwstr = PWSTR::null();
    if webview.DocumentTitle(&mut pwstr).is_err() {
        return String::new();
    }
    take_pwstr(pwstr)
}

pub struct WebViewEvents {
    pub on_load_started: Box<dyn Fn()>,
    pub on_load_finished: Box<dyn Fn(String, String)>,
    pub on_url_changed: Box<dyn Fn(String)>,
    pub on_title_changed: Box<dyn Fn(String)>,
    pub on_new_window: Box<dyn Fn(String)>,
    pub on_ipc: Box<dyn Fn(String)>,
}

pub struct WinWebView {
    controller: ICoreWebView2Controller,
    webview: ICoreWebView2,
    title: Rc<RefCell<String>>,
    visible: Cell<bool>,
}

impl Drop for WinWebView {
    fn drop(&mut self) {
        unsafe {
            let _ = self.controller.SetIsVisible(false);
            let _ = self.controller.Close();
        }
    }
}

thread_local! {
    static ENVIRONMENT: RefCell<Option<ICoreWebView2Environment>> = const { RefCell::new(None) };
}

fn environment(hardware_acceleration: bool) -> Result<ICoreWebView2Environment> {
    let existing = ENVIRONMENT.with(|cell| cell.borrow().clone());
    if let Some(env) = existing {
        return Ok(env);
    }
    let env = create_environment(hardware_acceleration)?;
    ENVIRONMENT.with(|cell| {
        *cell.borrow_mut() = Some(env.clone());
    });
    Ok(env)
}

fn create_environment(hardware_acceleration: bool) -> Result<ICoreWebView2Environment> {
    let data_dir = dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("lumen-1_browser")
        .join("webview2");
    std::fs::create_dir_all(&data_dir)?;

    let options = CoreWebView2EnvironmentOptions::default();
    let mut arguments =
        String::from("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection");
    if !hardware_acceleration {
        arguments.push_str(" --disable-gpu");
    }
    unsafe {
        options.set_additional_browser_arguments(arguments);
    }

    let (tx, rx) = std::sync::mpsc::channel();
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
        move |error_code, environment| {
            let result = (|| {
                error_code?;
                environment.ok_or_else(|| windows::core::Error::from(E_POINTER))
            })();
            let _ = tx.send(result);
            Ok(())
        },
    ));
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(data_dir.to_string_lossy().as_ref()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &handler,
        )?;
    }
    let result = webview2_com::wait_with_pump(rx)
        .map_err(|error| anyhow!("WebView2-Umgebung konnte nicht erstellt werden: {error}"))?;
    result.map_err(|error| anyhow!("WebView2-Umgebung konnte nicht erstellt werden: {error}"))
}

fn create_controller(
    hwnd: HWND,
    env: &ICoreWebView2Environment,
    private: bool,
) -> Result<ICoreWebView2Controller> {
    let (tx, rx) = std::sync::mpsc::channel();
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
        move |error_code, controller| {
            let result = (|| {
                error_code?;
                controller.ok_or_else(|| windows::core::Error::from(E_POINTER))
            })();
            let _ = tx.send(result);
            Ok(())
        },
    ));
    unsafe {
        let mut started = false;
        if private {
            if let Ok(env10) = env.cast::<ICoreWebView2Environment10>() {
                if let Ok(options) = env10.CreateCoreWebView2ControllerOptions() {
                    if options.SetIsInPrivateModeEnabled(true).is_ok() {
                        env10.CreateCoreWebView2ControllerWithOptions(hwnd, &options, &handler)?;
                        started = true;
                    }
                }
            }
        }
        if !started {
            env.CreateCoreWebView2Controller(hwnd, &handler)?;
        }
    }
    let result = webview2_com::wait_with_pump(rx)
        .map_err(|error| anyhow!("WebView2-Controller konnte nicht erstellt werden: {error}"))?;
    result.map_err(|error| anyhow!("WebView2-Controller konnte nicht erstellt werden: {error}"))
}

fn add_init_script(webview: &ICoreWebView2, script: &str) -> Result<()> {
    let script = HSTRING::from(script);
    let webview = webview.clone();
    AddScriptToExecuteOnDocumentCreatedCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| unsafe {
            webview
                .AddScriptToExecuteOnDocumentCreated(&script, &handler)
                .map_err(webview2_com::Error::WindowsError)
        }),
        Box::new(|error_code, _id| error_code),
    )?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn create(
    parent: &gtk::ApplicationWindow,
    private: bool,
    hardware_acceleration: bool,
    init_scripts: Vec<String>,
    html: Option<String>,
    url: Option<String>,
    events: WebViewEvents,
) -> Result<WinWebView> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let hwnd = hwnd_of(parent).ok_or_else(|| anyhow!("GTK-Fenster ist noch nicht realisiert"))?;
    let env = environment(hardware_acceleration)?;
    let controller = create_controller(hwnd, &env, private)?;
    let webview = unsafe { controller.CoreWebView2()? };
    let title = Rc::new(RefCell::new(String::new()));

    unsafe {
        let _ = controller.SetIsVisible(false);
        if let Ok(controller2) = controller.cast::<ICoreWebView2Controller2>() {
            let _ = controller2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                A: 255,
                R: 30,
                G: 30,
                B: 36,
            });
        }
        let settings = webview.Settings()?;
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(true);
        let _ = settings.SetIsZoomControlEnabled(true);
        if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
        }

        let mut token = 0;
        webview.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    if args.PermissionKind(&mut kind).is_ok()
                        && kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ
                    {
                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                    }
                }
                Ok(())
            })),
            &mut token,
        )?;

        let mut token = 0;
        let on_load_started = events.on_load_started;
        webview.add_ContentLoading(
            &ContentLoadingEventHandler::create(Box::new(move |sender, _| {
                if sender.is_some() {
                    on_load_started();
                }
                Ok(())
            })),
            &mut token,
        )?;

        let mut token = 0;
        let on_load_finished = events.on_load_finished;
        let title_for_load = Rc::clone(&title);
        webview.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |sender, _| {
                let Some(sender) = sender else {
                    return Ok(());
                };
                let uri = source_of(&sender);
                let page_title = title_for_load.borrow().clone();
                on_load_finished(uri, page_title);
                Ok(())
            })),
            &mut token,
        )?;

        let mut token = 0;
        let on_url_changed = events.on_url_changed;
        webview.add_SourceChanged(
            &SourceChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(sender) = sender {
                    on_url_changed(source_of(&sender));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let mut token = 0;
        let on_title_changed = events.on_title_changed;
        let title_for_event = Rc::clone(&title);
        webview.add_DocumentTitleChanged(
            &DocumentTitleChangedEventHandler::create(Box::new(move |sender, _| {
                if let Some(sender) = sender {
                    let value = title_of(&sender);
                    *title_for_event.borrow_mut() = value.clone();
                    on_title_changed(value);
                }
                Ok(())
            })),
            &mut token,
        )?;

        let mut token = 0;
        let on_new_window: Rc<dyn Fn(String) + 'static> = Rc::from(events.on_new_window);
        webview.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut uri = PWSTR::null();
                let target = if args.Uri(&mut uri).is_ok() {
                    take_pwstr(uri)
                } else {
                    String::new()
                };
                let _ = args.SetHandled(true);
                if !target.is_empty() {
                    let callback = Rc::clone(&on_new_window);
                    glib::idle_add_local_once(move || callback(target));
                }
                Ok(())
            })),
            &mut token,
        )?;

        let mut token = 0;
        let on_ipc = events.on_ipc;
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut message = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut message).is_ok() {
                    on_ipc(take_pwstr(message));
                }
                Ok(())
            })),
            &mut token,
        )?;

        for script in &init_scripts {
            add_init_script(&webview, script)?;
        }

        if let Some(html) = html {
            webview.NavigateToString(&HSTRING::from(html))?;
        } else if let Some(url) = url {
            webview.Navigate(&HSTRING::from(url))?;
        }
    }

    Ok(WinWebView {
        controller,
        webview,
        title,
        visible: Cell::new(false),
    })
}

impl WinWebView {
    pub fn load_url(&self, url: &str) {
        unsafe {
            if let Err(error) = self.webview.Navigate(&HSTRING::from(url)) {
                eprintln!("webview navigate error: {error}");
            }
        }
    }

    pub fn load_html(&self, html: &str) {
        unsafe {
            if let Err(error) = self.webview.NavigateToString(&HSTRING::from(html)) {
                eprintln!("webview load_html error: {error}");
            }
        }
    }

    pub fn go_back(&self) {
        unsafe {
            let _ = self.webview.GoBack();
        }
    }

    pub fn go_forward(&self) {
        unsafe {
            let _ = self.webview.GoForward();
        }
    }

    pub fn reload(&self) {
        unsafe {
            let _ = self.webview.Reload();
        }
    }

    pub fn uri(&self) -> Option<String> {
        let value = unsafe { source_of(&self.webview) };
        if value.is_empty() {
            None
        } else {
            Some(value)
        }
    }

    pub fn title(&self) -> Option<String> {
        let value = self.title.borrow().clone();
        if value.is_empty() {
            None
        } else {
            Some(value)
        }
    }

    pub fn set_visible(&self, visible: bool) {
        if self.visible.get() == visible {
            return;
        }
        self.visible.set(visible);
        unsafe {
            let _ = self.controller.SetIsVisible(visible);
        }
    }

    pub fn set_bounds(&self, x: i32, y: i32, width: i32, height: i32, scale: f64) {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let left = (x as f64 * scale).round() as i32;
        let top = (y as f64 * scale).round() as i32;
        let right = left + (width.max(0) as f64 * scale).round() as i32;
        let bottom = top + (height.max(0) as f64 * scale).round() as i32;
        unsafe {
            let _ = self.controller.SetBounds(RECT {
                left,
                top,
                right,
                bottom,
            });
        }
    }

    pub fn focus(&self) {
        unsafe {
            let _ = self
                .controller
                .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
        }
    }
}

const SHORTCUT_SCRIPT_TEMPLATE: &str = r#"(function () {
    var defs = __SHORTCUTS__;
    function parse(acc) {
        var mods = { ctrl: false, shift: false, alt: false, meta: false };
        var key = acc;
        while (key.length && key[0] === '<') {
            var end = key.indexOf('>');
            if (end < 0) break;
            var token = key.slice(1, end).toLowerCase();
            key = key.slice(end + 1);
            if (token === 'control' || token === 'ctrl' || token === 'primary') mods.ctrl = true;
            else if (token === 'shift') mods.shift = true;
            else if (token === 'alt' || token === 'mod1') mods.alt = true;
            else if (token === 'super' || token === 'meta') mods.meta = true;
        }
        var names = {
            comma: ',', period: '.', slash: '/', backslash: '\\', semicolon: ';',
            plus: '+', minus: '-', space: ' ', escape: 'Escape', return: 'Enter',
            enter: 'Enter', tab: 'Tab', backspace: 'Backspace', delete: 'Delete',
            home: 'Home', end: 'End', page_up: 'PageUp', page_down: 'PageDown',
            up: 'ArrowUp', down: 'ArrowDown', left: 'ArrowLeft', right: 'ArrowRight'
        };
        var lower = key.toLowerCase();
        if (names[lower]) key = names[lower];
        else if (key.length === 1) key = lower;
        return { ctrl: mods.ctrl, shift: mods.shift, alt: mods.alt, meta: mods.meta, key: key };
    }
    var table = defs.map(function (d) {
        return { action: d[0], m: parse(d[1]) };
    });
    window.addEventListener('keydown', function (event) {
        for (var i = 0; i < table.length; i++) {
            var m = table[i].m;
            var key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
            var keyMatch = key === m.key ||
                (m.key.length === 1 && event.code === 'Key' + m.key.toUpperCase()) ||
                (m.key.length === 1 && event.code === 'Digit' + m.key);
            if (keyMatch && event.ctrlKey === m.ctrl && event.shiftKey === m.shift &&
                event.altKey === m.alt && event.metaKey === m.meta) {
                event.preventDefault();
                event.stopPropagation();
                if (window.chrome && window.chrome.webview) {
                    window.chrome.webview.postMessage(table[i].action);
                }
                return;
            }
        }
    }, true);
})();"#;

pub fn shortcuts_script(shortcuts: &[(&str, &str)]) -> String {
    let mut items = Vec::new();
    for (action, accelerator) in shortcuts {
        if accelerator.trim().is_empty() {
            continue;
        }
        let action = serde_json::to_string(action).unwrap_or_else(|_| "\"\"".into());
        let accelerator = serde_json::to_string(accelerator).unwrap_or_else(|_| "\"\"".into());
        items.push(format!("[{action},{accelerator}]"));
    }
    SHORTCUT_SCRIPT_TEMPLATE.replace("__SHORTCUTS__", &format!("[{}]", items.join(",")))
}
