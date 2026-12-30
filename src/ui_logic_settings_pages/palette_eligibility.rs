//! Pane eligibility bitflags for command palette actions (zero bool struct fields).

/// Bitflags describing what the active pane currently supports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Eligibility {
    bits: u32,
    creation_target: Option<Result<(), &'static str>>,
}

impl Eligibility {
    pub const HAS_ROWS: u32 = 1 << 0;
    pub const MULTI_SELECT: u32 = 1 << 1;
    pub const DIR_WRITABLE: u32 = 1 << 2;
    pub const HAS_CLIPBOARD: u32 = 1 << 3;
    pub const IN_DUAL: u32 = 1 << 4;
    pub const HAS_PREVIEW: u32 = 1 << 5;
    pub const HAS_PDF: u32 = 1 << 6;
    pub const HAS_MEDIA: u32 = 1 << 7;
    pub const MULTI_TABS: u32 = 1 << 8;
    pub const IN_SEARCH: u32 = 1 << 9;
    pub const IN_TRASH: u32 = 1 << 10;
    pub const IN_RECENT: u32 = 1 << 11;
    pub const LIST_BUSY: u32 = 1 << 12;
    pub const CAN_BACK: u32 = 1 << 13;
    pub const CAN_FORWARD: u32 = 1 << 14;
    pub const CAN_PASTE: u32 = 1 << 15;
    pub const CAN_PASTE_AS: u32 = 1 << 16;
    pub const PASTE_WRITABLE: u32 = 1 << 17;
    pub const HAS_PASTE_CLIPBOARD: u32 = 1 << 18;
    pub const HAS_MOVE_CLIPBOARD: u32 = 1 << 19;
    pub const HAS_FILTER: u32 = 1 << 20;
    pub const HAS_EXT_THUMBS: u32 = 1 << 21;
    pub const HAS_UPDATE: u32 = 1 << 22;
    pub const HAS_JUMP: u32 = 1 << 23;
    pub const HAS_STOP_JOB: u32 = 1 << 24;

    pub const fn new(bits: u32) -> Self {
        Self { bits, creation_target: None }
    }

    pub const fn all_available() -> Self {
        Self::new(
            Self::HAS_ROWS
                | Self::DIR_WRITABLE
                | Self::HAS_CLIPBOARD
                | Self::IN_DUAL
                | Self::HAS_PREVIEW
                | Self::HAS_PDF
                | Self::HAS_MEDIA
                | Self::MULTI_TABS
                | Self::IN_SEARCH
                | Self::CAN_BACK
                | Self::CAN_FORWARD
                | Self::CAN_PASTE
                | Self::CAN_PASTE_AS
                | Self::PASTE_WRITABLE
                | Self::HAS_PASTE_CLIPBOARD
                | Self::HAS_MOVE_CLIPBOARD
                | Self::HAS_FILTER
                | Self::HAS_EXT_THUMBS
                | Self::HAS_UPDATE
                | Self::HAS_JUMP,
        )
    }

    pub fn set(&mut self, flag: u32, on: bool) {
        if on {
            self.bits |= flag;
        } else {
            self.bits &= !flag;
        }
    }

    pub const fn has(self, flag: u32) -> bool {
        self.bits & flag != 0
    }

    pub fn set_creation_target(&mut self, target: Result<(), &'static str>) {
        self.creation_target = Some(target);
    }

    /// Returns the catalog reason key when `action` cannot run in the current pane state.
    pub fn unavailable_reason(self, action: &str) -> Option<&'static str> {
        let writable =
            self.has(Self::DIR_WRITABLE) && !self.has(Self::IN_RECENT) && !self.has(Self::IN_TRASH);
        match action {
            "swapPanes" | "focusLeftPane" | "focusRightPane" | "openInOtherPane"
                if !self.has(Self::IN_DUAL) =>
            {
                Some("palette.reason.dual_only")
            }
            "tabNext" | "tabPrevious" | "tabMoveLeft" | "tabMoveRight" | "tabClose"
                if !self.has(Self::MULTI_TABS) =>
            {
                Some("palette.reason.one_tab")
            }
            "reveal" | "keepResults" if !self.has(Self::IN_SEARCH) => {
                Some("palette.reason.search_only")
            }
            "focusPreview" | "factsToggle" | "previewPageForward" | "previewPageBack"
            | "loadPreview"
                if !self.has(Self::HAS_PREVIEW) =>
            {
                Some("palette.reason.preview_only")
            }
            "zoomIn" | "zoomOut" | "expand" if !self.has(Self::HAS_PDF) => {
                if self.has(Self::HAS_PREVIEW) {
                    Some("palette.reason.pdf_only")
                } else {
                    Some("palette.reason.preview_only")
                }
            }
            "mute" if !self.has(Self::HAS_MEDIA) => Some("palette.reason.preview_only"),
            "historyBack" if !self.has(Self::CAN_BACK) => Some("palette.reason.no_history"),
            "historyForward" if !self.has(Self::CAN_FORWARD) => Some("palette.reason.no_history"),
            "toggleHidden" if self.has(Self::IN_RECENT) => Some("places.recent.hidden_refused"),
            "paste" => {
                if self.has(Self::IN_RECENT) {
                    Some("places.recent.paste_refused")
                } else if self.has(Self::CAN_PASTE) {
                    None
                } else if !self.has(Self::HAS_PASTE_CLIPBOARD) {
                    Some("paste.nothing")
                } else {
                    Some("palette.reason.read_only")
                }
            }
            "pasteAs" => {
                if self.has(Self::IN_RECENT) {
                    Some("places.recent.paste_refused")
                } else if self.has(Self::CAN_PASTE_AS) {
                    None
                } else if !self.has(Self::HAS_CLIPBOARD) {
                    Some("paste.nothing")
                } else {
                    Some("palette.reason.read_only")
                }
            }
            "movePaste" => {
                if self.has(Self::IN_RECENT) {
                    Some("places.recent.paste_refused")
                } else if !self.has(Self::HAS_MOVE_CLIPBOARD) {
                    Some("paste.nothing")
                } else if !self.has(Self::PASTE_WRITABLE) {
                    Some("palette.reason.read_only")
                } else {
                    None
                }
            }
            "newFolder" | "newFile" => match self.creation_target {
                Some(target) => target.err(),
                None if !writable => Some("palette.reason.read_only"),
                None => None,
            },
            "duplicate" => {
                if !self.has(Self::HAS_ROWS) {
                    Some("palette.reason.no_items")
                } else if self.has(Self::MULTI_SELECT) {
                    Some("palette.reason.single_item")
                } else if !writable {
                    Some("palette.reason.read_only")
                } else {
                    None
                }
            }
            "properties" => {
                if !self.has(Self::HAS_ROWS) {
                    Some("palette.reason.no_items")
                } else if self.has(Self::MULTI_SELECT) {
                    Some("palette.reason.single_item")
                } else {
                    None
                }
            }
            "rename" | "trash" | "deletePermanently" => {
                if !self.has(Self::HAS_ROWS) {
                    Some("palette.reason.no_items")
                } else if !self.has(Self::DIR_WRITABLE) && !self.has(Self::IN_TRASH) {
                    Some("palette.reason.read_only")
                } else {
                    None
                }
            }
            "open" | "openTab" | "preview" | "copy" | "cut" | "copyPath" | "copyAs" | "tags"
            | "carry" | "print" | "openInPlace" | "closeInPlace" | "toggleSelect"
            | "extendDown" | "extendUp" | "extendLeft" | "extendRight" | "invertSelection"
            | "selectAll" | "cursorDown" | "cursorUp" | "cursorFirst" | "cursorLast"
            | "pageDown" | "pageUp"
                if !self.has(Self::HAS_ROWS) =>
            {
                Some("palette.reason.no_items")
            }
            _ => None,
        }
    }
}
