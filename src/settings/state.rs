/// Settings state — enums and structs for the Settings page UI state.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsCategory {
    About,
    WifiBluetooth,
    Audio,
    Display,
    Touchscreen,
    Appearance,
    NavigationBar,
    ButtonMapping,
    Hotkeys,
    Git,
    Utilities,
    TaskManager,
    BackupRestore,
    Developer,
    Power,
    Credits,
}

impl SettingsCategory {
    pub const ALL: &'static [SettingsCategory] = &[
        SettingsCategory::About,
        SettingsCategory::WifiBluetooth,
        SettingsCategory::Audio,
        SettingsCategory::Display,
        SettingsCategory::Touchscreen,
        SettingsCategory::Appearance,
        SettingsCategory::NavigationBar,
        SettingsCategory::ButtonMapping,
        SettingsCategory::Hotkeys,
        SettingsCategory::Git,
        SettingsCategory::Utilities,
        SettingsCategory::TaskManager,
        SettingsCategory::BackupRestore,
        SettingsCategory::Developer,
        SettingsCategory::Power,
        SettingsCategory::Credits,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SettingsCategory::About => "About tuiOS",
            SettingsCategory::WifiBluetooth => "WiFi & Bluetooth",
            SettingsCategory::Audio => "Audio",
            SettingsCategory::Display => "Display",
            SettingsCategory::Touchscreen => "Touchscreen",
            SettingsCategory::Appearance => "Appearance",
            SettingsCategory::NavigationBar => "Navigation Bar",
            SettingsCategory::ButtonMapping => "Button Mapping",
            SettingsCategory::Hotkeys => "Hotkeys",
            SettingsCategory::Git => "Scripts & Git",
            SettingsCategory::Utilities => "Utilities",
            SettingsCategory::TaskManager => "Task Manager",
            SettingsCategory::BackupRestore => "Backup & Restore",
            SettingsCategory::Developer => "Developer",
            SettingsCategory::Credits => "Credits",
            SettingsCategory::Power => "Power",
        }
    }

    /// Returns true if this category is only available on Raspberry Pi.
    pub fn is_pi_only(&self) -> bool {
        matches!(
            self,
            SettingsCategory::WifiBluetooth | SettingsCategory::Audio
        )
    }

    /// Returns true if the current platform can use this category.
    pub fn is_available(&self) -> bool {
        if self.is_pi_only() {
            cfg!(target_os = "linux")
        } else {
            true
        }
    }
}

/// A page opened from inside a category rather than from the category list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubPage {
    BootAnimation,
    CategoryOrder,
    TaskBar,
    TaskBarStats,
    TaskBarColours,
    TaskBarRotation,
    ResourceAlerts,
    Backups,
    DevBranches,
    DevApprovals,
    DevRename,
    DevInspector,
    DevCrashes,
}

impl SubPage {
    pub fn label(&self) -> &'static str {
        match self {
            SubPage::BootAnimation => "Boot Up Animation",
            SubPage::CategoryOrder => "Custom Category Order",
            SubPage::TaskBar => "Task Manager Bar",
            SubPage::TaskBarStats => "Stats Shown",
            SubPage::TaskBarColours => "Status Colours",
            SubPage::TaskBarRotation => "Rotation",
            SubPage::ResourceAlerts => "Resource Alerts",
            SubPage::Backups => "Import Settings",
            SubPage::DevBranches => "Branches & Updates",
            SubPage::DevApprovals => "tuiOS Approved Apps",
            SubPage::DevRename => "Rename Apps",
            SubPage::DevInspector => "Settings Inspector",
            SubPage::DevCrashes => "Crash Reports",
        }
    }

    /// The page Back returns to, or None to leave the sub-page stack entirely.
    pub fn parent(&self) -> Option<SubPage> {
        match self {
            SubPage::TaskBarStats | SubPage::TaskBarColours | SubPage::TaskBarRotation => Some(SubPage::TaskBar),
            _ => None,
        }
    }
}

/// UI state for the Settings page.
#[derive(Debug, Clone)]
pub struct SettingsState {
    /// Index into SettingsCategory::ALL for the left pane.
    pub category_cursor: usize,
    /// Whether the right (content) pane is focused.
    pub in_right_pane: bool,
    /// Cursor position within the right pane items.
    pub right_cursor: usize,
    /// Scroll offset for the right pane content.
    pub right_scroll: usize,
    /// When true, the next key press will be captured as a button mapping.
    pub awaiting_key: bool,
    /// Terminal output from script execution (cleared on category switch).
    pub terminal_output: Vec<String>,
    /// Whether focus is inside the terminal output panel (Scripts & Git).
    pub terminal_focused: bool,
    /// Scroll offset for the terminal output panel.
    pub terminal_scroll: usize,
    /// When true, the current multi-option setting is in left/right cycling mode.
    pub editing_setting: bool,
    /// Sub-page opened from within the selected category.
    pub subpage: Option<SubPage>,
    /// Backup & Restore: backup list, open dialog, confirmed import.
    pub backup: super::pages::backup::BackupUi,
    /// Developer: lists, open dialog, the running branch switch or update.
    pub dev: super::pages::developer::DevUi,
}

impl SettingsState {
    pub fn new() -> Self {
        Self {
            category_cursor: 0,
            in_right_pane: false,
            right_cursor: 0,
            right_scroll: 0,
            awaiting_key: false,
            terminal_output: Vec::new(),
            terminal_focused: false,
            terminal_scroll: 0,
            editing_setting: false,
            subpage: None,
            backup: super::pages::backup::BackupUi::new(),
            dev: super::pages::developer::DevUi::new(),
        }
    }

    /// Get the currently selected category.
    pub fn selected_category(&self) -> SettingsCategory {
        SettingsCategory::ALL[self.category_cursor]
    }

    /// Reset right pane state when switching categories.
    pub fn reset_right_pane(&mut self) {
        self.right_cursor = 0;
        self.right_scroll = 0;
        self.terminal_output.clear();
        self.terminal_focused = false;
        self.terminal_scroll = 0;
        self.editing_setting = false;
        self.subpage = None;
        self.backup.dialog = None;
        self.dev.dialog = None;
    }

    pub fn dialog_open(&self) -> bool {
        self.backup.dialog.is_some() || self.dev.dialog.is_some()
    }
}
