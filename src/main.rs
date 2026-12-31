#![windows_subsystem = "windows"]
#![allow(unsafe_op_in_unsafe_fn)]
mod app; mod audio; mod cs2; mod edit; mod engine; mod export; mod gfx; mod library; mod mp4; mod player; mod ring; mod settings; mod shot; mod upload; mod video; mod view; mod voice; mod webp; mod win;
#[cfg(feature = "dev")]
mod dev;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    // Leaves a trace, since there is no console to print to.
    std::panic::set_hook(Box::new(|i| engine::log(&format!("crash: {i}"))));
    match a.get(1).map(String::as_str) {
        Some("--tray") => if let Err(e) = engine::run() { engine::log(&format!("tray: {e}")) },
        #[cfg(feature = "dev")]
        Some("--click") => dev::click(a.get(2).map_or("click.m4a", |s| s)),
        #[cfg(feature = "dev")]
        Some("--export") => dev::export(&a[2..]),
        #[cfg(feature = "dev")]
        Some("--capture") => dev::capture(a.get(2).and_then(|s| s.parse().ok()).unwrap_or(10), a.get(3).map_or("test.mp4", |s| s)),
        #[cfg(feature = "dev")]
        Some("--thumb") => for f in &a[2..] { dev::thumb(f) },
        #[cfg(feature = "dev")]
        Some("--clipboard") => dev::clipboard(),
        #[cfg(feature = "dev")]
        Some("--devices") => dev::devices(),
        #[cfg(feature = "dev")]
        Some("--cycle") => dev::cycle(a.get(2).and_then(|s| s.parse().ok()).unwrap_or(20)),
        #[cfg(feature = "dev")]
        Some("--align") => dev::align(a[2].parse().unwrap(), &a[3]),
        #[cfg(feature = "dev")]
        Some("--apps") => dev::apps(),
        #[cfg(feature = "dev")]
        Some("--upload") => dev::upload(&a[2], a.len() > 3),
        #[cfg(feature = "dev")]
        Some("--shots") => dev::shots(),
        Some(f) if !f.starts_with("--") => if let Err(e) = win::run(Some(&std::path::absolute(f).unwrap_or(f.into()))) { engine::log(&format!("player: {e}")) },
        // Not a file and nothing known.
        Some(f) if f != "--window" => {}
        _ => {
            if engine::find().is_none() { if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).arg("--tray").spawn(); } }
            if let Err(e) = win::run(None) { engine::log(&format!("window: {e}")) }
        }
    }
}
