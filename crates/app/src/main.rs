#![windows_subsystem = "windows"]

mod clean_view;
mod confirm;
mod disk_view;
mod figures;
mod found_line;
mod history_view;
mod icons;
mod marks;
mod moon;
mod projects_view;
mod row;
mod scrollbar;
mod selection;
mod session;
mod settings_view;
mod shell;
mod sky;
mod sky_view;
mod system;
mod theme;
mod tiles;
mod treemap;
mod ui;

use std::borrow::Cow;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use novilune_core::paths::SystemPaths;

fn main() -> anyhow::Result<()> {
    marks::start();
    // Asks the shell and every drive, while the graphics start here.
    let paths = std::thread::spawn(SystemPaths::detect);
    let app = gpui_platform::application().with_assets(icons::Assets);
    let paths = paths.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
    app.run(move |cx: &mut App| {
        let fonts = vec![
            Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Light.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../assets/fonts/Geist-Medium.ttf").as_slice()),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts) {
            eprintln!("Geist did not load, using the system font: {error:#}");
        }
        shell::bind_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1240.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(980.0), px(640.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("Novilune".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            app_id: Some("Novilune".into()),
            ..Default::default()
        };
        let opened =
            cx.open_window(options, |window, cx| cx.new(|cx| shell::Shell::new(paths, window, cx)));
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("The window did not open: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        cx.activate(true);
    });
    Ok(())
}
