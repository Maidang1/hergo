//! Native OS application menus and global GPUI keybindings.

use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType};
use herdr_ui_views::state::{
    CheckForUpdates, ClearPane, ClosePane, CloseWorkspace, CopyMode, CyclePaneNext,
    CyclePanePrevious, Find, FindNext, FindPrevious, FocusPaneDown, FocusPaneLeft, FocusPaneRight,
    FocusPaneUp, NewSshWorkspace, NewTab, NewWorkspace, NextTab, OpenAttention, OpenCommandPalette,
    OpenPlainWindow, OpenSettings, PreviousTab, Quit, ReconnectCore, RenamePane, RenameWorkspace,
    RestartCore, SaveLayoutTemplate, SplitHorizontal, SplitVertical, ToggleChanges, ToggleDetails,
    ToggleReminders, ToggleShortcutPanel, ToggleSidebar, ToggleZenMode, ToggleZoom,
};

/// Installs OS menu bar entries and global keybindings for `herdr-ui`.
pub fn install_menus_and_keybindings(cx: &mut App) {
    cx.bind_keys(default_keybindings());
    cx.set_menus(default_menus());
}

fn default_menus() -> Vec<Menu> {
    vec![
        Menu::new("Herdr UI").items([
            MenuItem::action("Settings...", OpenSettings),
            MenuItem::action("Check for Updates...", CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action("New Plain Terminal", OpenPlainWindow),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Quit Herdr UI", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Workspace...", NewWorkspace),
            MenuItem::action("New SSH Workspace...", NewSshWorkspace),
            MenuItem::action("New Terminal", NewTab),
            MenuItem::separator(),
            MenuItem::action("Rename Workspace...", RenameWorkspace),
            MenuItem::action("Save Layout Template...", SaveLayoutTemplate),
            MenuItem::separator(),
            MenuItem::action("Close Pane", ClosePane),
            MenuItem::action("Close Workspace...", CloseWorkspace),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", gpui::NoAction, OsAction::Cut),
            MenuItem::os_action("Copy", gpui::NoAction, OsAction::Copy),
            MenuItem::os_action("Paste", gpui::NoAction, OsAction::Paste),
            MenuItem::os_action("Select All", gpui::NoAction, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Find in Terminal...", Find),
            MenuItem::action("Find Next", FindNext),
            MenuItem::action("Find Previous", FindPrevious),
            MenuItem::action("Enter Copy Mode", CopyMode),
            MenuItem::separator(),
            MenuItem::action("Clear Terminal", ClearPane),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette...", OpenCommandPalette),
            MenuItem::separator(),
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Toggle Details Inspector", ToggleDetails),
            MenuItem::action("Toggle Changes & Git Diff", ToggleChanges),
            MenuItem::action("Toggle Reminders", ToggleReminders),
            MenuItem::action("Toggle Shortcut Reference", ToggleShortcutPanel),
            MenuItem::separator(),
            MenuItem::action("Toggle Zoom Pane", ToggleZoom),
            MenuItem::action("Toggle Zen Mode", ToggleZenMode),
        ]),
        Menu::new("Panes").items([
            MenuItem::action("Split Right", SplitVertical),
            MenuItem::action("Split Down", SplitHorizontal),
            MenuItem::action("Rename Pane...", RenamePane),
            MenuItem::separator(),
            MenuItem::action("Focus Left", FocusPaneLeft),
            MenuItem::action("Focus Right", FocusPaneRight),
            MenuItem::action("Focus Up", FocusPaneUp),
            MenuItem::action("Focus Down", FocusPaneDown),
            MenuItem::separator(),
            MenuItem::action("Previous Pane", CyclePanePrevious),
            MenuItem::action("Next Pane", CyclePaneNext),
            MenuItem::action("Jump to Attention", OpenAttention),
        ]),
        Menu::new("Core").items([
            MenuItem::action("Reconnect Core", ReconnectCore),
            MenuItem::action("Restart Core Server", RestartCore),
        ]),
    ]
}

fn default_keybindings() -> Vec<KeyBinding> {
    #[cfg(target_os = "macos")]
    {
        vec![
            KeyBinding::new("cmd-t", NewTab, None),
            KeyBinding::new("cmd-shift-n", NewWorkspace, None),
            KeyBinding::new("cmd-d", SplitVertical, None),
            KeyBinding::new("cmd-shift-d", SplitHorizontal, None),
            KeyBinding::new("cmd-w", ClosePane, None),
            KeyBinding::new("cmd-[", CyclePanePrevious, None),
            KeyBinding::new("cmd-]", CyclePaneNext, None),
            KeyBinding::new("cmd-shift-[", PreviousTab, None),
            KeyBinding::new("cmd-shift-]", NextTab, None),
            KeyBinding::new("cmd-alt-left", FocusPaneLeft, None),
            KeyBinding::new("cmd-alt-right", FocusPaneRight, None),
            KeyBinding::new("cmd-alt-up", FocusPaneUp, None),
            KeyBinding::new("cmd-alt-down", FocusPaneDown, None),
            KeyBinding::new("cmd-b", ToggleSidebar, None),
            KeyBinding::new("cmd-i", ToggleDetails, None),
            KeyBinding::new("cmd-shift-g", ToggleChanges, None),
            KeyBinding::new("cmd-j", OpenAttention, None),
            KeyBinding::new("cmd-f", Find, None),
            KeyBinding::new("cmd-g", FindNext, None),
            KeyBinding::new("cmd-shift-g", FindPrevious, Some("Terminal")),
            KeyBinding::new("cmd-k", ClearPane, None),
            KeyBinding::new("cmd-p", OpenCommandPalette, None),
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("ctrl-cmd-z", ToggleZenMode, None),
            KeyBinding::new("cmd-/", ToggleShortcutPanel, None),
            KeyBinding::new("cmd-q", Quit, None),
        ]
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut keys = vec![
            KeyBinding::new("ctrl-shift-t", NewTab, None),
            KeyBinding::new("ctrl-shift-n", NewWorkspace, None),
            KeyBinding::new("ctrl-shift-d", SplitVertical, None),
            KeyBinding::new("ctrl-shift-w", ClosePane, None),
            KeyBinding::new("ctrl-pageup", PreviousTab, None),
            KeyBinding::new("ctrl-pagedown", NextTab, None),
            KeyBinding::new("ctrl-shift-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-shift-j", OpenAttention, None),
            KeyBinding::new("ctrl-shift-f", Find, None),
            KeyBinding::new("ctrl-shift-g", FindNext, None),
            KeyBinding::new("ctrl-shift-k", ClearPane, None),
            KeyBinding::new("ctrl-shift-z", ToggleZenMode, None),
            KeyBinding::new("ctrl-shift-,", OpenSettings, None),
            KeyBinding::new("ctrl-shift-p", OpenCommandPalette, None),
        ];
        #[cfg(target_os = "windows")]
        {
            keys.extend([
                KeyBinding::new("ctrl-shift-e", SplitHorizontal, None),
                KeyBinding::new("ctrl-shift-pageup", CyclePanePrevious, None),
                KeyBinding::new("ctrl-shift-pagedown", CyclePaneNext, None),
                KeyBinding::new("ctrl-shift-left", FocusPaneLeft, None),
                KeyBinding::new("ctrl-shift-right", FocusPaneRight, None),
                KeyBinding::new("ctrl-shift-up", FocusPaneUp, None),
                KeyBinding::new("ctrl-shift-down", FocusPaneDown, None),
                KeyBinding::new("ctrl-shift-h", FindPrevious, None),
            ]);
        }
        #[cfg(not(target_os = "windows"))]
        {
            keys.extend([
                KeyBinding::new("ctrl-alt-d", SplitHorizontal, None),
                KeyBinding::new("ctrl-shift-[", CyclePanePrevious, None),
                KeyBinding::new("ctrl-shift-]", CyclePaneNext, None),
                KeyBinding::new("ctrl-alt-left", FocusPaneLeft, None),
                KeyBinding::new("ctrl-alt-right", FocusPaneRight, None),
                KeyBinding::new("ctrl-alt-up", FocusPaneUp, None),
                KeyBinding::new("ctrl-alt-down", FocusPaneDown, None),
                KeyBinding::new("ctrl-alt-g", FindPrevious, None),
            ]);
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keybindings_parse_without_panicking() {
        let bindings = default_keybindings();
        assert!(!bindings.is_empty());
        let menus = default_menus();
        assert!(menus.len() >= 5);
    }
}
