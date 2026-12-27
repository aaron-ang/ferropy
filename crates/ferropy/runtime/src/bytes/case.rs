//! Methods that test or change the case and kind of ASCII characters.

use std::mem;

use super::{PyBytes, is_space};

impl PyBytes {
    fn map(&self, change: impl FnMut(u8) -> u8) -> Self {
        Self(self.0.iter().copied().map(change).collect())
    }

    /// Uppercase the ASCII letters.
    #[must_use]
    pub fn upper(&self) -> Self {
        self.map(|byte| byte.to_ascii_uppercase())
    }

    /// Lowercase the ASCII letters.
    #[must_use]
    pub fn lower(&self) -> Self {
        self.map(|byte| byte.to_ascii_lowercase())
    }

    /// Exchange uppercase and lowercase ASCII letters.
    #[must_use]
    pub fn swapcase(&self) -> Self {
        self.map(|byte| {
            if byte.is_ascii_uppercase() {
                byte.to_ascii_lowercase()
            } else {
                byte.to_ascii_uppercase()
            }
        })
    }

    /// Uppercase the first byte and lowercase the others.
    #[must_use]
    pub fn capitalize(&self) -> Self {
        let mut first = true;
        self.map(|byte| {
            if mem::take(&mut first) {
                byte.to_ascii_uppercase()
            } else {
                byte.to_ascii_lowercase()
            }
        })
    }

    /// Uppercase the first letter of each run of letters and lowercase the
    /// others.
    #[must_use]
    pub fn title(&self) -> Self {
        let mut inside = false;
        self.map(|byte| {
            let start = !inside;
            inside = byte.is_ascii_alphabetic();
            if start {
                byte.to_ascii_uppercase()
            } else {
                byte.to_ascii_lowercase()
            }
        })
    }

    // Report whether there is a byte and every one passes `test`.
    fn every(&self, test: impl Fn(u8) -> bool) -> bool {
        !self.0.is_empty() && self.0.iter().copied().all(test)
    }

    /// Report whether every byte is an ASCII letter or digit.
    #[must_use]
    pub fn isalnum(&self) -> bool {
        self.every(|byte| byte.is_ascii_alphanumeric())
    }

    /// Report whether every byte is an ASCII letter.
    #[must_use]
    pub fn isalpha(&self) -> bool {
        self.every(|byte| byte.is_ascii_alphabetic())
    }

    /// Report whether every byte is ASCII, as empty bytes are.
    #[must_use]
    pub fn isascii(&self) -> bool {
        self.0.is_ascii()
    }

    /// Report whether every byte is an ASCII digit.
    #[must_use]
    pub fn isdigit(&self) -> bool {
        self.every(|byte| byte.is_ascii_digit())
    }

    /// Report whether every byte is ASCII whitespace.
    #[must_use]
    pub fn isspace(&self) -> bool {
        self.every(is_space)
    }

    /// Report whether there is a lowercase letter and no uppercase one.
    #[must_use]
    pub fn islower(&self) -> bool {
        self.0.iter().any(u8::is_ascii_lowercase) && !self.0.iter().any(u8::is_ascii_uppercase)
    }

    /// Report whether there is an uppercase letter and no lowercase one.
    #[must_use]
    pub fn isupper(&self) -> bool {
        self.0.iter().any(u8::is_ascii_uppercase) && !self.0.iter().any(u8::is_ascii_lowercase)
    }

    /// Report whether there is a letter, and exactly the first letter of
    /// each run of letters is uppercase.
    #[must_use]
    pub fn istitle(&self) -> bool {
        self.0.iter().any(u8::is_ascii_alphabetic) && self.title() == *self
    }
}
