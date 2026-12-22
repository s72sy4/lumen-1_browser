use crate::{adblock, history::BrowserData, settings::Settings, theme};
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use webkit2gtk::{
    HardwareAccelerationPolicy, Settings as WebSettings, URIRequestExt, WebViewExt,
    WebViewExtManual,
};

#[cfg(target_os = "windows")]
use crate::webview_win::{self, WebViewEvents, WinWebView};

struct Tab {
    #[cfg(target_os = "linux")]
    webview: webkit2gtk::WebView,
    #[cfg(target_os = "windows")]
    webview: Option<WinWebView>,
    #[cfg(target_os = "windows")]
    id: u64,
    row: gtk::ListBoxRow,
    indicator: gtk::Label,
    is_start: bool,
    private: bool,
}

pub struct TabManager {
    tabs: RefCell<Vec<Tab>>,
    active: Cell<usize>,
    container: gtk::Box,
    list: gtk::ListBox,
    progress: gtk::ProgressBar,
    spinner: gtk::Spinner,
    private_badge: gtk::Label,
    url_entry: gtk::Entry,
    settings: Rc<RefCell<Settings>>,
    data: Rc<RefCell<BrowserData>>,
    weak_self: RefCell<Weak<Self>>,
    #[cfg(target_os = "windows")]
    window: gtk::ApplicationWindow,
    #[cfg(target_os = "windows")]
    next_id: Cell<u64>,
    #[cfg(target_os = "windows")]
    content_visible: Cell<bool>,
    #[cfg(target_os = "windows")]
    progress_target: Cell<f64>,
}

impl TabManager {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        container: gtk::Box,
        panel: gtk::Box,
        progress: gtk::ProgressBar,
        spinner: gtk::Spinner,
        private_badge: gtk::Label,
        url_entry: gtk::Entry,
        settings: Rc<RefCell<Settings>>,
        data: Rc<RefCell<BrowserData>>,
        window: gtk::ApplicationWindow,
    ) -> Rc<Self> {
        #[cfg(not(target_os = "windows"))]
        let _ = &window;

        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::Single);
        list.set_widget_name("lumen-1_browser-tab-list");
        panel.pack_start(&list, true, true, 0);

        let manager = Rc::new(Self {
            tabs: RefCell::new(Vec::new()),
            active: Cell::new(0),
            container,
            list,
            progress,
            spinner,
            private_badge,
            url_entry,
            settings,
            data,
            weak_self: RefCell::new(Weak::new()),
            #[cfg(target_os = "windows")]
            window,
            #[cfg(target_os = "windows")]
            next_id: Cell::new(0),
            #[cfg(target_os = "windows")]
            content_visible: Cell::new(true),
            #[cfg(target_os = "windows")]
            progress_target: Cell::new(0.0),
        });

        let weak: Weak<Self> = Rc::downgrade(&manager);
        manager.list.connect_row_activated(move |_, row| {
            if let Some(manager) = weak.upgrade() {
                let index = manager.tabs.borrow().iter().position(|tab| tab.row == *row);
                if let Some(index) = index {
                    manager.set_active(index);
                }
            }
        });

        #[cfg(target_os = "windows")]
        {
            let weak_bounds = Rc::downgrade(&manager);
            manager.container.connect_size_allocate(move |_, _| {
                if let Some(manager) = weak_bounds.upgrade() {
                    manager.update_bounds();
                }
            });
        }

        *manager.weak_self.borrow_mut() = Rc::downgrade(&manager);
        manager
    }

    pub fn new_tab(&self, url: &str, private: bool) {
        let is_start = url == "lumen-1-browser://start";

        let indicator = gtk::Label::new(Some("●"));
        indicator.set_widget_name("lumen-1_browser-tab-indicator");
        indicator.set_no_show_all(true);
        indicator.hide();

        let label = gtk::Label::new(Some("Startseite"));
        label.set_xalign(0.0);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        if private {
            label.set_label("Privater Tab");
        }

        #[cfg(target_os = "linux")]
        let webview = self.create_linux_webview(url, is_start, private, &label);

        #[cfg(target_os = "windows")]
        let (id, webview) = self.create_windows_webview(url, is_start, private, &label);

        let close = gtk::Button::with_label("×");
        close.set_widget_name("lumen-1_browser-tab-close");
        close.set_tooltip_text(Some("Tab schließen"));

        let row_box = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row_box.pack_start(&indicator, false, false, 0);
        row_box.pack_start(&label, true, true, 0);
        row_box.pack_start(&close, false, false, 0);

        let row = gtk::ListBoxRow::new();
        row.set_widget_name("lumen-1_browser-tab");
        row.add(&row_box);
        row.show_all();
        self.list.add(&row);

        let weak_for_close = self.weak_self.borrow().clone();
        let row_for_close = row.clone();
        close.connect_clicked(move |_| {
            if let Some(manager) = weak_for_close.upgrade() {
                let index = manager
                    .tabs
                    .borrow()
                    .iter()
                    .position(|tab| tab.row == row_for_close);
                if let Some(index) = index {
                    manager.close_tab(index);
                }
            }
        });

        self.tabs.borrow_mut().push(Tab {
            #[cfg(target_os = "linux")]
            webview,
            #[cfg(target_os = "windows")]
            webview,
            #[cfg(target_os = "windows")]
            id,
            row,
            indicator,
            is_start,
            private,
        });
        let index = self.tabs.borrow().len() - 1;
        self.set_active(index);
    }

    #[cfg(target_os = "linux")]
    fn create_linux_webview(
        &self,
        url: &str,
        is_start: bool,
        private: bool,
        label: &gtk::Label,
    ) -> webkit2gtk::WebView {
        let content_manager = adblock::user_content_manager(self.settings.borrow().adblock);
        let webview = if private {
            let context = webkit2gtk::WebContext::new_ephemeral();
            webkit2gtk::WebView::new_with_context_and_user_content_manager(
                &context,
                &content_manager,
            )
        } else {
            webkit2gtk::WebView::with_user_content_manager(&content_manager)
        };
        let policy = if self.settings.borrow().hardware_acceleration {
            HardwareAccelerationPolicy::Always
        } else {
            HardwareAccelerationPolicy::Never
        };
        let web_settings = WebSettings::builder()
            .hardware_acceleration_policy(policy)
            .build();
        webview.set_settings(&web_settings);

        let weak_for_create = self.weak_self.borrow().clone();
        webview.connect_create(move |_, action| {
            let manager = weak_for_create.upgrade()?;
            let url = action
                .request()
                .and_then(|request| request.uri())
                .map(|uri| uri.to_string())
                .unwrap_or_else(|| "about:blank".to_string());
            manager.new_tab(&url, false);
            let view = {
                let tabs = manager.tabs.borrow();
                tabs.last()
                    .map(|tab| tab.webview.clone().upcast::<gtk::Widget>())
            };
            view
        });

        let data_for_history = Rc::clone(&self.data);
        let retried = Rc::new(Cell::new(false));
        let spinner_for_load = self.spinner.clone();
        let weak_for_url = self.weak_self.borrow().clone();
        let adblock_enabled = self.settings.borrow().adblock;
        webview.connect_load_changed(move |view, event| {
            if event == webkit2gtk::LoadEvent::Started {
                spinner_for_load.start();
            }
            if event == webkit2gtk::LoadEvent::Committed || event == webkit2gtk::LoadEvent::Finished
            {
                if let Some(uri) = view.uri() {
                    if let Some(manager) = weak_for_url.upgrade() {
                        let active_uri = manager
                            .tabs
                            .borrow()
                            .get(manager.active.get())
                            .and_then(|tab| tab.webview.uri());
                        if active_uri.as_deref() == Some(uri.as_ref()) {
                            if uri.starts_with("lumen-1-browser://") {
                                manager.url_entry.set_text("");
                            } else {
                                manager.url_entry.set_text(&uri);
                            }
                        }
                    }
                }
            }
            if event != webkit2gtk::LoadEvent::Finished {
                return;
            }
            spinner_for_load.stop();
            if adblock_enabled {
                let is_youtube = view
                    .uri()
                    .map(|uri| uri.contains("youtube.com"))
                    .unwrap_or(false);
                if is_youtube {
                    view.evaluate_javascript(
                        adblock::youtube_cleaner_js(),
                        None,
                        None,
                        None::<&gio::Cancellable>,
                        |_| {},
                    );
                }
            }
            if !private {
                if let Some(uri) = view.uri() {
                    let title = view
                        .title()
                        .map(|title| title.to_string())
                        .unwrap_or_else(|| uri.to_string());
                    data_for_history
                        .borrow_mut()
                        .add_history(uri.to_string(), title);
                }
            }
        });

        webview.connect_load_failed(move |view, _, uri, error| {
            let message = error.message();
            if !retried.get()
                && (message.contains("unterbrochen") || message.contains("interrupted"))
            {
                retried.set(true);
                let view = view.clone();
                let uri = uri.to_string();
                glib::timeout_add_local_once(Duration::from_millis(200), move || {
                    view.load_uri(&uri);
                });
            }
            false
        });

        let progress_for_load = self.progress.clone();
        webview.connect_estimated_load_progress_notify(move |view| {
            let fraction = view.estimated_load_progress();
            progress_for_load.set_fraction(if fraction >= 0.999 { 0.0 } else { fraction });
        });

        let title_label = label.clone();
        let private_title = private;
        let start_title = is_start;
        webview.connect_notify_local(Some("title"), move |view, _| {
            if start_title {
                title_label.set_label(if private_title {
                    "Privater Tab"
                } else {
                    "Startseite"
                });
                return;
            }
            if let Some(title) = view.title() {
                let text = if private_title {
                    format!("Privat · {}", title)
                } else {
                    title.to_string()
                };
                title_label.set_label(&text);
            }
        });

        if is_start {
            let current = self.settings.borrow();
            let html = theme::start_page_html(
                current.wallpaper.as_deref(),
                current.transparent,
                current.language,
            );
            webview.load_html(&html, Some("lumen-1-browser://start"));
        } else {
            webview.load_uri(url);
        }
        webview
    }

    #[cfg(target_os = "windows")]
    fn create_windows_webview(
        &self,
        url: &str,
        is_start: bool,
        private: bool,
        label: &gtk::Label,
    ) -> (u64, Option<WinWebView>) {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        let weak = self.weak_self.borrow().clone();

        let current = self.settings.borrow();
        let html = if is_start {
            Some(theme::start_page_html(
                current.wallpaper.as_deref(),
                current.transparent,
                current.language,
            ))
        } else {
            None
        };
        let initial_url = if is_start {
            None
        } else {
            Some(url.to_string())
        };

        let mut scripts: Vec<String> = Vec::new();
        if current.adblock {
            scripts.push(adblock::css_injection_script());
            scripts.push(adblock::youtube_cleaner_script());
        }
        scripts.push(webview_win::shortcuts_script(&[
            ("tab-list", current.tab_shortcut.as_str()),
            ("new-tab", current.new_tab_shortcut.as_str()),
            ("close-tab", current.close_tab_shortcut.as_str()),
            ("focus-url", current.url_shortcut.as_str()),
            ("bookmark", current.bookmark_shortcut.as_str()),
            ("settings", current.settings_shortcut.as_str()),
            ("private-tab", current.private_shortcut.as_str()),
        ]));

        let data = Rc::clone(&self.data);
        let spinner = self.spinner.clone();
        let progress = self.progress.clone();
        let window = self.window.clone();
        let title_label = label.clone();

        let events = WebViewEvents {
            on_load_started: {
                let spinner = spinner.clone();
                let progress = progress.clone();
                let weak = weak.clone();
                Box::new(move || {
                    spinner.start();
                    progress.set_fraction(0.35);
                    #[cfg(target_os = "windows")]
                    if let Some(manager) = weak.upgrade() {
                        manager.animate_progress_to(0.62);
                        manager.reapply_opacity();
                    }
                    #[cfg(not(target_os = "windows"))]
                    let _ = &weak;
                })
            },
            on_load_finished: {
                let weak = weak.clone();
                let data = Rc::clone(&data);
                let spinner = spinner.clone();
                let progress = progress.clone();
                let title_label = title_label.clone();
                Box::new(move |uri: String, title: String| {
                    spinner.stop();
                    #[cfg(target_os = "windows")]
                    {
                        let _ = &progress;
                        if let Some(manager) = weak.upgrade() {
                            manager.animate_progress_to(0.0);
                            manager.reapply_opacity();
                            let delayed = weak.clone();
                            glib::timeout_add_local_once(
                                std::time::Duration::from_millis(150),
                                move || {
                                    if let Some(manager) = delayed.upgrade() {
                                        manager.reapply_opacity();
                                    }
                                },
                            );
                        }
                    }
                    #[cfg(not(target_os = "windows"))]
                    progress.set_fraction(0.0);
                    if let Some(manager) = weak.upgrade() {
                        manager.update_url_if_active(id, &uri);
                    }
                    set_tab_title(&title_label, is_start, private, &title);
                    if !private
                        && !is_start
                        && !uri.is_empty()
                        && !uri.starts_with("lumen-1-browser://")
                        && !uri.starts_with("about:")
                    {
                        let entry_title = if title.is_empty() {
                            uri.clone()
                        } else {
                            title
                        };
                        data.borrow_mut().add_history(uri, entry_title);
                    }
                })
            },
            on_url_changed: {
                let weak = weak.clone();
                Box::new(move |uri: String| {
                    if let Some(manager) = weak.upgrade() {
                        manager.update_url_if_active(id, &uri);
                    }
                })
            },
            on_title_changed: {
                let title_label = title_label.clone();
                Box::new(move |title: String| {
                    set_tab_title(&title_label, is_start, private, &title);
                })
            },
            on_new_window: {
                let weak = weak.clone();
                Box::new(move |uri: String| {
                    if uri.is_empty() {
                        return;
                    }
                    if let Some(manager) = weak.upgrade() {
                        manager.new_tab(&uri, false);
                    }
                })
            },
            on_ipc: {
                let window = window.clone();
                Box::new(move |action: String| {
                    let action = action.trim().to_string();
                    if action.is_empty() {
                        return;
                    }
                    let window = window.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(action) =
                            gio::prelude::ActionMapExt::lookup_action(&window, &action)
                        {
                            action.activate(None);
                        }
                    });
                })
            },
        };

        let created = webview_win::create(
            &self.window,
            private,
            current.hardware_acceleration,
            scripts,
            html,
            initial_url,
            events,
        );
        drop(current);
        match created {
            Ok(webview) => (id, Some(webview)),
            Err(error) => {
                crate::dialogs::error_dialog(
                    &self.window,
                    &format!("WebView2 konnte nicht gestartet werden: {error}"),
                );
                (id, None)
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn update_url_if_active(&self, id: u64, uri: &str) {
        let tabs = self.tabs.borrow();
        let Some(active) = tabs.get(self.active.get()) else {
            return;
        };
        if active.id != id {
            return;
        }
        if active.is_start
            || uri.starts_with("lumen-1-browser://")
            || uri.starts_with("about:")
            || uri.is_empty()
        {
            self.url_entry.set_text("");
        } else {
            self.url_entry.set_text(uri);
        }
    }

    #[cfg(target_os = "windows")]
    fn animate_progress_to(&self, target: f64) {
        self.progress_target.set(target);
        let weak = self.weak_self.borrow().clone();
        let progress = self.progress.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(16), move || {
            let Some(manager) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let goal = manager.progress_target.get();
            let current = progress.fraction();
            let delta = goal - current;
            if delta.abs() < 0.01 {
                progress.set_fraction(goal);
                return glib::ControlFlow::Break;
            }
            progress.set_fraction(current + delta * 0.22);
            glib::ControlFlow::Continue
        });
    }

    #[cfg(target_os = "windows")]
    fn reapply_opacity(&self) {
        let settings = self.settings.borrow();
        let value = if settings.transparent {
            settings.opacity
        } else {
            1.0
        };
        crate::webview_win::set_window_opacity(&self.window, value);
    }

    #[cfg(target_os = "windows")]
    pub fn update_bounds(&self) {
        if self.tabs.borrow().is_empty() {
            return;
        }
        let allocation = self.container.allocation();
        let offset = self
            .container
            .translate_coordinates(&self.window, 0, 0)
            .or_else(|| {
                let content = self.container.window()?.origin();
                let top = self.window.window()?.origin();
                Some((content.0 - top.0, content.1 - top.1))
            });
        let Some((x, y)) = offset else {
            return;
        };
        let scale = self.window.scale_factor().max(1) as f64;
        let width = allocation.width();
        let height = allocation.height();
        for tab in self.tabs.borrow().iter() {
            if let Some(webview) = &tab.webview {
                webview.set_bounds(x, y, width, height, scale);
            }
        }
    }

    pub fn set_content_visible(&self, visible: bool) {
        #[cfg(target_os = "windows")]
        {
            self.content_visible.set(visible);
            let tabs = self.tabs.borrow();
            for (index, tab) in tabs.iter().enumerate() {
                if let Some(webview) = &tab.webview {
                    webview.set_visible(visible && index == self.active.get());
                }
            }
            drop(tabs);
            if visible {
                self.update_bounds();
                let tabs = self.tabs.borrow();
                if let Some(tab) = tabs.get(self.active.get()) {
                    if let Some(webview) = &tab.webview {
                        webview.focus();
                    }
                }
            }
        }
        #[cfg(not(target_os = "windows"))]
        let _ = visible;
    }

    pub fn set_active(&self, index: usize) {
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(index) {
            #[cfg(target_os = "linux")]
            {
                for child in self.container.children() {
                    self.container.remove(&child);
                }
                self.container.pack_start(&tab.webview, true, true, 0);
                self.container.show_all();
            }
            for (current_index, current_tab) in tabs.iter().enumerate() {
                current_tab.row.style_context().remove_class("active-tab");
                current_tab.indicator.hide();
                #[cfg(target_os = "windows")]
                if let Some(webview) = &current_tab.webview {
                    webview.set_visible(current_index == index && self.content_visible.get());
                }
            }
            tab.row.style_context().add_class("active-tab");
            tab.indicator.show();
            self.list.select_row(Some(&tab.row));
            if tab.private {
                self.private_badge.show();
            } else {
                self.private_badge.hide();
            }
            self.active.set(index);
            #[cfg(target_os = "windows")]
            {
                self.update_bounds();
                self.reapply_opacity();
            }
        }
    }

    pub fn close_tab(&self, index: usize) {
        {
            let mut tabs = self.tabs.borrow_mut();
            if index >= tabs.len() {
                return;
            }
            let tab = tabs.remove(index);
            self.list.remove(&tab.row);
        }
        let count = self.tabs.borrow().len();
        if count == 0 {
            #[cfg(target_os = "linux")]
            for child in self.container.children() {
                self.container.remove(&child);
            }
            self.new_tab("lumen-1-browser://start", false);
        } else {
            self.set_active(index.min(count - 1));
        }
    }

    pub fn close_active(&self) {
        self.close_tab(self.active.get());
    }

    pub fn load_active(&self, url: &str) {
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(self.active.get()) {
            #[cfg(target_os = "linux")]
            tab.webview.load_uri(url);
            #[cfg(target_os = "windows")]
            if let Some(webview) = &tab.webview {
                webview.load_url(url);
            }
        }
    }

    pub fn go_back(&self) {
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(self.active.get()) {
            #[cfg(target_os = "linux")]
            tab.webview.go_back();
            #[cfg(target_os = "windows")]
            if let Some(webview) = &tab.webview {
                webview.go_back();
            }
        }
    }

    pub fn go_forward(&self) {
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(self.active.get()) {
            #[cfg(target_os = "linux")]
            tab.webview.go_forward();
            #[cfg(target_os = "windows")]
            if let Some(webview) = &tab.webview {
                webview.go_forward();
            }
        }
    }

    pub fn reload(&self) {
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(self.active.get()) {
            #[cfg(target_os = "linux")]
            tab.webview.reload();
            #[cfg(target_os = "windows")]
            if let Some(webview) = &tab.webview {
                webview.reload();
            }
        }
    }

    pub fn bookmark_active(&self) {
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(self.active.get()) {
            if tab.private {
                return;
            }
            #[cfg(target_os = "linux")]
            let found = tab.webview.uri().map(|uri| {
                let title = tab
                    .webview
                    .title()
                    .map(|title| title.to_string())
                    .unwrap_or_else(|| uri.to_string());
                (uri.to_string(), title)
            });
            #[cfg(target_os = "windows")]
            let found = tab.webview.as_ref().and_then(|webview| {
                if tab.is_start {
                    return None;
                }
                webview.uri().map(|uri| {
                    let title = webview.title().unwrap_or_else(|| uri.clone());
                    (uri, title)
                })
            });
            if let Some((uri, title)) = found {
                self.data.borrow_mut().add_bookmark(uri, title);
            }
        }
    }

    pub fn refresh_start_page(&self) {
        let current = self.settings.borrow();
        let tabs = self.tabs.borrow();
        if let Some(tab) = tabs.get(self.active.get()) {
            if tab.is_start {
                let html = theme::start_page_html(
                    current.wallpaper.as_deref(),
                    current.transparent,
                    current.language,
                );
                #[cfg(target_os = "linux")]
                tab.webview
                    .load_html(&html, Some("lumen-1-browser://start"));
                #[cfg(target_os = "windows")]
                if let Some(webview) = &tab.webview {
                    webview.load_html(&html);
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn set_tab_title(label: &gtk::Label, is_start: bool, private: bool, title: &str) {
    if is_start {
        label.set_label(if private {
            "Privater Tab"
        } else {
            "Startseite"
        });
        return;
    }
    if title.is_empty() {
        return;
    }
    let text = if private {
        format!("Privat · {}", title)
    } else {
        title.to_string()
    };
    label.set_label(&text);
}
