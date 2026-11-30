use crate::App;
use gpui::{actions, Action, KeyBinding, Menu, MenuItem};

actions!(
    git_scylla_menu,
    [
        Preferences,
        Quit,
        OpenRepository,
        CloneRepository,
        InitializeRepository,
        RefreshRepository,
        ShowLaunchpad,
        ShowCommitGraph,
        CommandPalette,
        Minimize,
    ]
);

pub(super) fn install(cx: &mut gpui::App) {
    on_workspace_action::<OpenRepository>(cx, App::pick_open);
    on_workspace_action::<CloneRepository>(cx, |app| app.dialog("Clone repository", ""));
    on_workspace_action::<InitializeRepository>(cx, App::pick_init);
    on_workspace_action::<RefreshRepository>(cx, |app| app.action("Refresh", &[]));
    on_workspace_action::<ShowLaunchpad>(cx, |app| {
        app.settings = false;
        app.editing = None;
        app.tab = "Launchpad".into();
        app.refresh_repo_summaries();
    });
    on_workspace_action::<ShowCommitGraph>(cx, |app| {
        app.settings = false;
        app.editing = None;
        app.working_tree();
    });
    on_workspace_action::<CommandPalette>(cx, App::toggle_command_palette);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Minimize, cx| {
        if let Some(active) = cx.active_window() {
            let _ = active.update(cx, |_, window, _| window.minimize_window());
        }
    });

    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-,", Preferences, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-o", OpenRepository, None),
        KeyBinding::new("cmd-r", RefreshRepository, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-,", Preferences, None),
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-o", OpenRepository, None),
        KeyBinding::new("ctrl-r", RefreshRepository, None),
        KeyBinding::new("ctrl-m", Minimize, None),
    ]);
    cx.set_menus(vec![
        Menu {
            name: "GitScylla".into(),
            items: vec![
                MenuItem::action("Preferences…", Preferences),
                MenuItem::separator(),
                MenuItem::action("Quit GitScylla", Quit),
            ],
        },
        Menu {
            name: "Repository".into(),
            items: vec![
                MenuItem::action("Open Repository…", OpenRepository),
                MenuItem::action("Clone Repository…", CloneRepository),
                MenuItem::action("Initialize Repository…", InitializeRepository),
                MenuItem::separator(),
                MenuItem::action("Refresh Repository", RefreshRepository),
            ],
        },
        Menu {
            name: "View".into(),
            items: vec![
                MenuItem::action("Command Palette…", CommandPalette),
                MenuItem::separator(),
                MenuItem::action("Launchpad", ShowLaunchpad),
                MenuItem::action("Commit Graph", ShowCommitGraph),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![MenuItem::action("Minimize", Minimize)],
        },
    ]);
}

fn on_workspace_action<A: Action>(
    cx: &mut gpui::App,
    run: fn(&mut App),
) {
    cx.on_action(move |_: &A, cx| {
        let Some(window) = cx.active_window().and_then(|window| window.downcast::<App>()) else {
            return;
        };
        let _ = window.update(cx, |app, window, cx| {
            if window.is_window_active() && !app.modal_focus.is_focused(window) && !app.has_focused_popup() {
                run(app);
                cx.notify();
            }
        });
    });
}
