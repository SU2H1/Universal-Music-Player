//! 2.55: Windows Firewall, for `firewall.rs`: what its rules say about this program, read without
//! any permission, and the one rule that lets paired devices in, written by this program started
//! once more as an administrator (`ARG`; Windows asks the user).
//!
//! Only UDP matters: it is what the connection of `linkctl.rs` comes in by. A rule that blocks the
//! program wins over every rule that allows it, and Windows writes such rules by itself when its
//! own question is refused or closed, so those are turned off, not only another one added.

use windows::core::{w, Interface, BSTR, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::NetworkManagement::WindowsFirewall::{
    INetFwPolicy2, INetFwRule, NetFwPolicy2, NetFwRule, NET_FW_ACTION_ALLOW, NET_FW_ACTION_BLOCK, NET_FW_PROFILE2_ALL, NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE,
    NET_FW_PROFILE2_PUBLIC, NET_FW_RULE_DIR_IN,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// The argument the program is started with as an administrator.
pub const ARG: &str = "--allow-paired-devices";
/// The rule's name in Windows Firewall (the uninstaller removes it by this name).
const RULE: &str = "Universal Music Player (paired devices)";
const ABOUT: &str = "Lets the devices paired with Universal Music Player by a code use its library from any network. The app lets no other device in.";
const UDP: i32 = 17;
const ANY: i32 = 256;

struct Com(bool);

impl Com {
    fn new() -> Com {
        // SAFETY: undone by `drop()` on the same thread
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: only after a call that succeeded
            unsafe { CoUninitialize() }
        }
    }
}

/// This program, as the rules name it.
fn program() -> Option<String> {
    Some(std::env::current_exe().ok()?.to_string_lossy().into_owned())
}

/// The rules for UDP that comes in to `program`.
fn rules(policy: &INetFwPolicy2, program: &str) -> windows::core::Result<Vec<INetFwRule>> {
    let mut out = vec![];
    // SAFETY: COM calls on objects this function holds; `Next` fills one VARIANT at a time
    unsafe {
        let all: IEnumVARIANT = policy.Rules()?._NewEnum()?.cast()?;
        loop {
            let mut one = [VARIANT::default()];
            let mut got = 0;
            if all.Next(&mut one, &mut got).is_err() || got == 0 {
                return Ok(out);
            }
            let Ok(rule) = IDispatch::try_from(&one[0]).and_then(|d| d.cast::<INetFwRule>()) else { continue };
            let ours = rule.ApplicationName().is_ok_and(|a| a.to_string().to_lowercase() == program.to_lowercase());
            if ours && rule.Direction() == Ok(NET_FW_RULE_DIR_IN) && rule.Protocol().is_ok_and(|p| p == UDP || p == ANY) {
                out.push(rule);
            }
        }
    }
}

fn policy() -> windows::core::Result<INetFwPolicy2> {
    // SAFETY: a plain COM object
    unsafe { CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER) }
}

/// Whether the firewall lets paired devices reach this program on every network it is connected to
/// now (None: it could not be read).
pub fn allowed() -> Option<bool> {
    let _com = Com::new();
    match look() {
        Ok(yes) => yes,
        Err(e) => {
            realhires::applog::warning("Link", &format!("Windows Firewall could not be read: {e}"));
            None
        }
    }
}

fn look() -> windows::core::Result<Option<bool>> {
    let Some(program) = program() else { return Ok(None) };
    let policy = policy()?;
    let rules = rules(&policy, &program)?;
    // SAFETY: COM calls on objects this function holds
    unsafe {
        let now = policy.CurrentProfileTypes()?;
        for profile in [NET_FW_PROFILE2_DOMAIN, NET_FW_PROFILE2_PRIVATE, NET_FW_PROFILE2_PUBLIC] {
            if now & profile.0 == 0 || policy.get_FirewallEnabled(profile)? == VARIANT_FALSE {
                continue;
            }
            let has = |action| {
                rules.iter().any(|r| {
                    r.Enabled().is_ok_and(|e| e != VARIANT_FALSE) && r.Action() == Ok(action) && r.Profiles().is_ok_and(|p| p & profile.0 != 0)
                })
            };
            let open = policy.get_DefaultInboundAction(profile)? == NET_FW_ACTION_ALLOW;
            if has(NET_FW_ACTION_BLOCK) || !(open || has(NET_FW_ACTION_ALLOW)) {
                return Ok(Some(false));
            }
        }
    }
    Ok(Some(true))
}

/// Asks the user, by Windows's question for an administrator's permission, and writes the rule;
/// whether paired devices are let in now.
pub fn ask() -> bool {
    let Some(program) = program() else { return false };
    let _com = Com::new();
    let (file, args) = (HSTRING::from(program), HSTRING::from(ARG));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings live until the call has returned; the handle is closed here
    let code = unsafe {
        if ShellExecuteExW(&mut info).is_err() || info.hProcess.is_invalid() {
            realhires::applog::info("Link", "Windows was not allowed to let paired devices in.");
            return false;
        }
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        code
    };
    let yes = code == 0 && look().ok().flatten() != Some(false);
    realhires::applog::info("Link", if yes { "Windows Firewall lets paired devices in now." } else { "Windows Firewall still keeps paired devices out." });
    yes
}

/// What the program does when it is started with `ARG`: its exit code. It only touches the rules
/// about itself.
pub fn main() -> i32 {
    let _com = Com::new();
    i32::from(allow().is_err())
}

fn allow() -> windows::core::Result<()> {
    let program = program().ok_or_else(windows::core::Error::empty)?;
    let policy = policy()?;
    let mut done = false;
    // SAFETY: COM calls on objects this function holds
    unsafe {
        for r in rules(&policy, &program)? {
            if r.Action()? == NET_FW_ACTION_BLOCK {
                r.SetEnabled(VARIANT_FALSE)?;
            } else if r.Name()? == RULE {
                r.SetProfiles(NET_FW_PROFILE2_ALL.0)?;
                r.SetEnabled(VARIANT_TRUE)?;
                done = true;
            }
        }
        if done {
            return Ok(());
        }
        let rule: INetFwRule = CoCreateInstance(&NetFwRule, None, CLSCTX_INPROC_SERVER)?;
        rule.SetName(&BSTR::from(RULE))?;
        rule.SetDescription(&BSTR::from(ABOUT))?;
        rule.SetApplicationName(&BSTR::from(program))?;
        rule.SetProtocol(UDP)?;
        rule.SetDirection(NET_FW_RULE_DIR_IN)?;
        rule.SetProfiles(NET_FW_PROFILE2_ALL.0)?;
        rule.SetAction(NET_FW_ACTION_ALLOW)?;
        rule.SetEnabled(VARIANT_TRUE)?;
        policy.Rules()?.Add(&rule)
    }
}

#[cfg(test)]
mod tests {
    /// The rules can be read by everyone; a test program has none of its own.
    #[test]
    fn the_firewall_can_be_read_255() {
        let _com = super::Com::new();
        let policy = super::policy().unwrap();
        assert!(super::rules(&policy, &super::program().unwrap()).unwrap().is_empty());
        assert!(super::rules(&policy, "C:\\nothing\\here.exe").unwrap().is_empty());
        assert!(super::allowed().is_some());
    }
}
