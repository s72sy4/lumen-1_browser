# lumen-1_browser

Ein schlanker Browser für Arch Linux (Wayland) und Windows mit GTK3 – unter Linux mit WebKitGTK, unter Windows mit WebView2.

**Windows Beta:** [Lumen-1 Browser für Windows 11 herunterladen](https://github.com/s72sy4/lumen-1_browser/releases/download/windows-beta/Lumen-1.Browser.exe) · Wenn ihr den Browser auf Windows 10/11 testet und Bugs entdeckt, merkt das kurz an. Schreibt mir eine Discord-DM und der Fehler wird behoben. Vielen Dank!(Gleiches gilt auch für Linux.)

## Features

- Leichtgewichtig und schnell
- Sauberes Design mit flüssigen Animationen
- Farben passen sich dem gewählten Wallpaper an

## Screenshots

![Startseite](assets/screenshots/startseite.png)

![Startseite maximiert](assets/screenshots/startseite-gross.png)

![Transparenz-Modus](assets/screenshots/transparenz.png) (Transparenzmodus 30% )


## Installation

### Release

```bash
mkdir lumen-browser && cd lumen-browser
curl -LO https://github.com/s72sy4/lumen-1_browser/releases/download/v0.1.6/aur-submission.tar.gz
tar -xzf aur-submission.tar.gz
makepkg -si
```

`aur-submission.tar.gz` enthält `PKGBUILD` und `.SRCINFO`. Der Source-Tarball liegt ebenfalls im Release.

### Aus dem Quellcode

```bash
git clone https://github.com/s72sy4/lumen-1_browser.git
cd lumen-1_browser
cargo build --release
./target/release/lumen-1_browser
```

Benötigt: `rust`/`cargo`, `gtk3`, `webkit2gtk-4.1`. Für `makepkg` zusätzlich `base-devel`.

## Windows

Unter Windows bleibt die GTK3-Oberfläche erhalten; als Browser-Engine kommt die **WebView2 Runtime** (Microsoft Edge WebView2, bei Windows 11 vorinstalliert) zum Einsatz. Der private Modus nutzt die WebView2-InPrivate-Funktion, Adblock- und Shortcut-Skripte werden über WebView2-Injektion eingebunden.

### Portable Version

Im Ordner `dist/lumen-1_browser-win64` liegt ein fertiges, portables Paket:

- `Lumen-1 Browser.cmd` startet den Browser (setzt alle nötigen Env-Variablen)
- `bin/` enthält die Exe, `WebView2Loader.dll` und die GTK3-/GDK-Runtime-DLLs
- `lib/gdk-pixbuf-2.0/...`, `share/`, `etc/fonts/` für Bildlader, Schemas und Fonts
- `assets/` mit Wallpapers und Icon

Der Ordner kann beliebig verschoben oder kopiert werden; es ist keine Installation nötig, nur die WebView2 Runtime muss vorhanden sein.

Als **einzelne Datei** gibt es außerdem `dist/Lumen-1 Browser.exe` (ca. 36 MB). Beim ersten Start entpackt sie das Paket nach `%LOCALAPPDATA%\lumen-1_browser\app` und startet den Browser; weitere Starts gehen direkt ohne erneutes Entpacken. Der Quellcode des Launchers liegt unter `tools/lumen_launcher`.

### Aus dem Quellcode

Benötigt: Rust, MSYS2 mit `mingw-w64-x86_64-gtk3` (GTK3, pkg-config, gcc) sowie der GNU-Target-Toolchain:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup target add x86_64-pc-windows-gnu --toolchain stable-x86_64-pc-windows-gnu
$env:Path = "$env:USERPROFILE\.cargo\bin;C:\msys64\mingw64\bin;" + $env:Path
$env:PKG_CONFIG_PATH = "C:\msys64\mingw64\lib\pkgconfig;C:\msys64\mingw64\share\pkgconfig"
cargo +stable-x86_64-pc-windows-gnu build --release --target x86_64-pc-windows-gnu
```

Zum direkten Starten der Exe aus `target\x86_64-pc-windows-gnu\release` müssen `WebView2Loader.dll` (aus `webview2-com-sys` im Cargo-Registry-Cache, Unterordner `x64`) und die GTK3-DLLs aus `C:\msys64\mingw64\bin` erreichbar sein; alternativ `lib/gdk-pixbuf-2.0/2.10.0/loaders` mit `webp-pixbuf-loader` und die Assets mitliefern (wie im `dist`-Paket). WebView2-Daten liegen unter `%LOCALAPPDATA%\lumen-1_browser\webview2`.

## Tastenkürzel

| Kürzel | Funktion |
| --- | --- |
| `Strg+L` | Tab-Liste ein-/ausblenden |
| `Strg+T` | Neuer Tab |
| `Strg+W` | Tab schließen |
| `Strg+K` | Adressleiste fokussieren |
| `Strg+D` | Lesezeichen |
| `Strg+Shift+N` | Privater Tab |
| `Strg+,` | Einstellungen |
| `Esc` | Overlays schließen |

## Wallpapers

Die mitgelieferten Wallpapers liegen unter `assets/wallpapers`. In den Einstellungen können zusätzlich eigene Bilder aus dem Pictures-Verzeichnis oder per Datei-Dialog gewählt werden; die Akzentfarben passen sich sofort an.
