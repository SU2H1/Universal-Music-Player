//! 2.55: whether the system's firewall lets paired devices reach this app (`linkctl.rs`).
//!
//! Windows Firewall keeps out what nobody allowed, and what the user once refused; it asks only
//! when a program opens its first port, and then mostly for home networks, while a VPN's network
//! is a public one to it. So the app looks at the rules itself (`firewall_win.rs`), and when a
//! device is paired it asks the user once, with Windows's own question for an administrator's
//! permission. macOS asks by itself, and Linux desktops keep nothing out unless told to.

use std::sync::Arc;

/// The firewall as the app asks it (the tests have their own).
#[derive(Clone)]
pub struct Firewall {
    /// whether it lets the app be reached; None: there is none to ask, or it could not be read
    pub allowed: Arc<dyn Fn() -> Option<bool> + Send + Sync>,
    /// asks the user to change that; whether it does now
    pub ask: Arc<dyn Fn() -> bool + Send + Sync>,
}

impl Default for Firewall {
    fn default() -> Firewall {
        #[cfg(all(windows, not(test)))]
        return Firewall { allowed: Arc::new(crate::firewall_win::allowed), ask: Arc::new(crate::firewall_win::ask) };
        #[cfg(not(all(windows, not(test))))]
        Firewall { allowed: Arc::new(|| None), ask: Arc::new(|| false) }
    }
}
