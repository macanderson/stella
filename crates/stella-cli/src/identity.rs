//! Who is running this command, and how that is known.
//!
//! The governance ledgers name a person for each decision. Stella signs nobody
//! in, so a name here is the best the machine offers, and each one carries what
//! it rests on ([`IdentityBasis`]).

use stella_records::records::IdentityBasis;

/// A name for a ledger, with what it rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) name: String,
    pub(crate) basis: IdentityBasis,
}

/// The account this process runs under.
///
/// The operating system answers on Unix. `USER` is not asked, because whoever
/// starts a command can set it to any name. An account with no name, which is common
/// in a container, is recorded by its number.
pub(crate) fn account() -> Identity {
    #[cfg(unix)]
    {
        // SAFETY: `geteuid` takes no arguments, touches no pointers, and cannot
        // fail. It is unsafe only because it is an extern fn.
        let uid = unsafe { libc::geteuid() };
        Identity {
            name: account_name(uid).unwrap_or_else(|| format!("uid-{uid}")),
            basis: IdentityBasis::OsAccount,
        }
    }
    #[cfg(not(unix))]
    Identity {
        name: environment_name().unwrap_or_else(|| "local".to_owned()),
        basis: IdentityBasis::Environment,
    }
}

/// The login name the account database gives `uid`.
#[cfg(unix)]
fn account_name(uid: libc::uid_t) -> Option<String> {
    let mut entry = std::mem::MaybeUninit::<libc::passwd>::uninit();
    // Room for one entry. A larger one answers `ERANGE`, and the caller then
    // records the number.
    let mut strings = [0 as libc::c_char; 16 * 1024];
    let mut found = std::ptr::null_mut();
    // SAFETY: every pointer is to a live local, and the length passed is the
    // length of the buffer it describes.
    let status = unsafe {
        libc::getpwuid_r(
            uid,
            entry.as_mut_ptr(),
            strings.as_mut_ptr(),
            strings.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() {
        return None;
    }
    // SAFETY: a zero status and a non-null result mean the call filled `entry`.
    let entry = unsafe { entry.assume_init() };
    if entry.pw_name.is_null() {
        return None;
    }
    // SAFETY: `pw_name` is not null. It points at a terminated string inside
    // `strings`, which is still in scope.
    let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) };
    let name = name.to_str().ok()?.to_owned();
    (!name.is_empty()).then_some(name)
}

fn environment_name() -> Option<String> {
    ["USER", "USERNAME"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|name| !name.is_empty())
}

/// `git config user.email`, the name a reviewer sees on a commit.
fn git_email() -> Option<String> {
    let output = std::process::Command::new("git")
        .args(["config", "user.email"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let email = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!email.is_empty()).then_some(email)
}

/// Who approves an enforcement change: the name given, else the Git identity,
/// else the account.
pub(crate) fn approver(stated: Option<&str>) -> Identity {
    let named = |name: String, basis| Identity { name, basis };
    match stated {
        Some(name) => named(name.to_owned(), IdentityBasis::Stated),
        None => git_email().map_or_else(account, |email| named(email, IdentityBasis::GitConfig)),
    }
}

/// Is `author` the same person as `approver`, as far as this machine can tell?
///
/// The two ledgers name one person two ways. Keeping a record writes the
/// account. Approving it writes the Git email. If only the strings were
/// compared, anyone could approve their own record. So every name this account
/// goes by counts as one person.
pub(crate) fn is_same_person(author: &str, approver: &str) -> bool {
    if author == approver {
        return true;
    }
    let own: Vec<String> = [Some(account().name), environment_name(), git_email()]
        .into_iter()
        .flatten()
        .collect();
    both_among(&own, author, approver)
}

fn both_among(own: &[String], author: &str, approver: &str) -> bool {
    own.iter().any(|name| name == author) && own.iter().any(|name| name == approver)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `USER` is not consulted, so setting it does not change who is recorded.
    #[cfg(unix)]
    #[test]
    fn the_account_is_the_one_the_system_reports() {
        let id = std::process::Command::new("id")
            .arg("-un")
            .output()
            .unwrap();
        let expected = String::from_utf8_lossy(&id.stdout).trim().to_owned();
        let account = account();
        assert_eq!(account.basis, IdentityBasis::OsAccount);
        if id.status.success() {
            assert_eq!(account.name, expected);
        } else {
            assert!(account.name.starts_with("uid-"));
        }
    }

    #[test]
    fn a_stated_approver_is_recorded_as_stated() {
        assert_eq!(
            approver(Some("lead@example.test")),
            Identity {
                name: "lead@example.test".to_owned(),
                basis: IdentityBasis::Stated
            }
        );
    }

    /// One person, two names: the shape every self-approval had.
    #[test]
    fn two_names_of_one_account_are_one_person() {
        let own = ["ada".to_owned(), "ada@example.test".to_owned()];
        assert!(both_among(&own, "ada", "ada@example.test"));
        assert!(!both_among(&own, "ada", "lead@example.test"));
        assert!(!both_among(&own, "grace", "ada@example.test"));
        assert!(is_same_person("grace", "grace"));
    }
}
