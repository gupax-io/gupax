//---------------------------------------------------------------------------------------------------- [ErrorState] struct
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum ErrorButtons {
    UseDetectedLocalNode((u16, u16)),
    UseNonSyncedNode,
    ConfirmExternalBind(NodeLaunch),
    StayQuit,
    TrayOnClose,
    ResetState,
    ResetNode,
    Okay,
    Quit,
    WindowsAdmin,
    Debug,
    WarnUpdate(WarnUpdateData),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WarnUpdateData {
    pub yes_button: String,
    pub no_button: String,
    pub name: String,
}

// What waits for the answer to the warning of an RPC bound outside this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeLaunch {
    None,
    Start,
    Restart,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorFerris {
    Happy,
    Cute,
    Oops,
    Error,
    Panic,
    #[cfg(target_os = "windows")]
    Admin,
}

impl ErrorFerris {
    // egui keeps the first picture loaded for a URI.
    pub fn image(self) -> egui::Image<'static> {
        use crate::utils::ferris::*;
        use egui::Image;

        match self {
            Self::Happy => Image::from_bytes("bytes://happy.png", FERRIS_HAPPY),
            Self::Cute => Image::from_bytes("bytes://cute.png", FERRIS_CUTE),
            Self::Oops => Image::from_bytes("bytes://oops.png", FERRIS_OOPS),
            Self::Error => Image::from_bytes("bytes://error.png", FERRIS_ERROR),
            Self::Panic => Image::from_bytes("bytes://panic.png", FERRIS_PANIC),
            #[cfg(target_os = "windows")]
            Self::Admin => Image::from_bytes("bytes://admin.png", FERRIS_ADMIN),
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ErrorState {
    pub error: bool,           // Is there an error?
    pub msg: String,           // What message to display?
    pub ferris: ErrorFerris,   // Which ferris to display?
    pub buttons: ErrorButtons, // Which buttons to display?
    pub quit_twice: bool, // This indicates the user tried to quit on the [ask_before_quit] screen
    // The screen under the quit confirmation.
    covered: Option<(String, ErrorFerris, ErrorButtons)>,
}

impl Default for ErrorState {
    fn default() -> Self {
        Self::new()
    }
}

impl ErrorState {
    pub fn new() -> Self {
        Self {
            error: false,
            msg: "Unknown Error".to_string(),
            ferris: ErrorFerris::Oops,
            buttons: ErrorButtons::Okay,
            quit_twice: false,
            covered: None,
        }
    }

    // Convenience function to enable the [App] error state
    pub fn set(&mut self, msg: impl Into<String>, ferris: ErrorFerris, buttons: ErrorButtons) {
        if self.error {
            // If a panic error is already set and there isn't an [Okay] confirm or another [Panic], return
            if self.ferris == ErrorFerris::Panic
                && (buttons != ErrorButtons::Okay || ferris != ErrorFerris::Panic)
            {
                return;
            }
        }
        *self = Self {
            error: true,
            msg: msg.into(),
            ferris,
            buttons,
            quit_twice: false,
            covered: None,
        };
    }

    pub fn add(&mut self, msg: impl Into<String>, ferris: ErrorFerris, buttons: ErrorButtons) {
        if self.error {
            self.msg = format!("{}\n\n{}", self.msg.trim_end(), msg.into());
        } else {
            self.set(msg, ferris, buttons);
        }
    }

    // Just sets the current state to new, resetting it.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn ask_quit(&mut self) {
        let covered = if self.buttons == ErrorButtons::StayQuit {
            self.covered.take()
        } else {
            self.error
                .then(|| (self.msg.clone(), self.ferris, self.buttons.clone()))
        };
        self.set("", ErrorFerris::Oops, ErrorButtons::StayQuit);
        self.quit_twice = true;
        // A pending panic stays on screen.
        if self.buttons == ErrorButtons::StayQuit {
            self.covered = covered;
        }
    }

    pub fn stay(&mut self) {
        match self.covered.take() {
            Some((msg, ferris, buttons)) => self.set(msg, ferris, buttons),
            None => self.reset(),
        }
    }
}

#[cfg(test)]
mod test {
    use super::{ErrorButtons, ErrorFerris, ErrorState};

    #[test]
    fn added_message_keeps_the_buttons_of_a_pending_error() {
        let mut error_state = ErrorState::new();
        error_state.add("Moved", ErrorFerris::Error, ErrorButtons::Okay);
        assert!(error_state.error);
        assert_eq!(error_state.msg, "Moved");
        assert_eq!(error_state.buttons, ErrorButtons::Okay);
        let merge = "Merge\n\n";
        error_state.set(merge, ErrorFerris::Error, ErrorButtons::ResetState);
        error_state.add("Moved", ErrorFerris::Oops, ErrorButtons::Okay);
        assert_eq!(error_state.msg, "Merge\n\nMoved");
        assert_eq!(error_state.ferris, ErrorFerris::Error);
        assert_eq!(error_state.buttons, ErrorButtons::ResetState);
    }

    #[test]
    fn each_ferris_has_its_own_image_uri() {
        use ErrorFerris::*;

        let ferrises = [
            Happy,
            Cute,
            Oops,
            Error,
            Panic,
            #[cfg(target_os = "windows")]
            Admin,
        ];
        let uris: std::collections::HashSet<_> = ferrises
            .iter()
            .map(|ferris| ferris.image().uri().map(str::to_owned))
            .collect();
        assert_eq!(uris.len(), ferrises.len(), "{uris:?}");
    }

    #[test]
    fn stay_shows_again_the_screen_under_the_quit_confirmation() {
        let mut error_state = ErrorState::new();
        error_state.set("Moved", ErrorFerris::Error, ErrorButtons::Okay);
        error_state.ask_quit();
        assert_eq!(error_state.buttons, ErrorButtons::StayQuit);
        assert!(error_state.quit_twice);
        // A second question keeps the screen under the first one.
        error_state.ask_quit();
        error_state.stay();
        assert_eq!(error_state.msg, "Moved");
        assert_eq!(error_state.ferris, ErrorFerris::Error);
        assert_eq!(error_state.buttons, ErrorButtons::Okay);
        assert!(!error_state.quit_twice);
        error_state.reset();
        error_state.ask_quit();
        error_state.stay();
        assert!(!error_state.error);
    }
}
