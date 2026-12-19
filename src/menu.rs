use crate::App;
use gpui::{actions, Action, Context, Div, InteractiveElement, KeyBinding, Menu, MenuItem};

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
        ShowRepositoryManagement,
        ShowCommitGraph,
        CommandPalette,
        Minimize,
    ]
);

pub(super) fn install(cx: &mut gpui::App) {
    cx.on_action(|_: &Quit, cx| cx.defer(|cx| {
        for handle in cx.windows().into_iter().filter_map(|w| w.downcast::<App>()) {
            if handle.update(cx, |app, window, cx| {
                if !app.guard_draft() { return false; }
                window.activate_window();
                cx.notify();
                true
            }).unwrap_or(true) { return; }
        }
        cx.quit();
    }));
    cx.on_action(|_: &Minimize, cx| {
        if let Some(active) = cx.active_window() {
            // Defer so `active.update` does not re-enter the window currently dispatching this action.
            cx.defer(move |cx| {
                let _ = active.update(cx, |_, window, _| window.minimize_window());
            });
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
                MenuItem::action("Repository Management", ShowRepositoryManagement),
                MenuItem::action("Commit Graph", ShowCommitGraph),
            ],
        },
        Menu {
            name: "Window".into(),
            items: vec![MenuItem::action("Minimize", Minimize)],
        },
    ]);
}

/// Attaches workspace menu-bar and shortcut action handlers directly to the root element.
/// Running inside element action dispatch avoids re-entrant `window.update` failures that
/// silently dropped global `cx.on_action` handlers while a window was dispatching an action.
pub(crate) fn attach_workspace_actions(root: Div, cx: &Context<App>) -> Div {
    let root = attach_workspace_action::<Preferences>(root, cx, App::open_preferences);
    let root = attach_workspace_action::<OpenRepository>(root, cx, App::pick_open);
    let root = attach_workspace_action::<CloneRepository>(root, cx, |app| {
        app.dialog("Clone repository", "");
    });
    let root = attach_workspace_action::<InitializeRepository>(root, cx, App::pick_init);
    let root = attach_workspace_action::<RefreshRepository>(
        root,
        cx,
        App::refresh_workspace_and_gitlab,
    );
    let root = attach_workspace_action::<ShowLaunchpad>(root, cx, App::show_launchpad);
    let root = attach_workspace_action::<ShowRepositoryManagement>(
        root,
        cx,
        App::show_repository_management,
    );
    let root = attach_workspace_action::<ShowCommitGraph>(root, cx, |app| {
        app.settings = false;
        app.editing = None;
        app.working_tree();
    });
    attach_workspace_action::<CommandPalette>(root, cx, App::toggle_command_palette)
}

fn attach_workspace_action<A: Action>(
    root: Div,
    cx: &Context<App>,
    run: fn(&mut App),
) -> Div {
    root.on_action(cx.listener(move |app, _: &A, window, cx| {
        if !app.modal_focus.is_focused(window) && !app.has_focused_popup() {
            run(app);
            cx.notify();
        }
    }))
}
