//! Why the keychain failed, for the log of `--debug`.
//!
//! The text of such an error comes from a library or from another program, and can hold the very secret that was asked
//! for. So nothing of it is copied: what is given here was chosen from words that stand in this file.

use keyring_core::Error;

/// The kind of the error, and what is known about the one behind it.
pub(crate) fn cause(error: &Error) -> (&'static str, &'static str) {
    match error {
        Error::PlatformFailure(behind) => ("PlatformFailure", behind_it(&**behind)),
        Error::NoStorageAccess(behind) => ("NoStorageAccess", behind_it(&**behind)),
        Error::NoEntry => ("NoEntry", ""),
        Error::BadEncoding(_) => ("BadEncoding", ""),
        Error::BadDataFormat(..) => ("BadDataFormat", ""),
        Error::BadStoreFormat(_) => ("BadStoreFormat", ""),
        Error::TooLong(..) => ("TooLong", ""),
        Error::Invalid(..) => ("Invalid", ""),
        Error::Ambiguous(_) => ("Ambiguous", ""),
        Error::NoDefaultStore => ("NoDefaultStore", ""),
        Error::NotSupportedByStore(_) => ("NotSupportedByStore", ""),
        _ => ("another kind", ""),
    }
}

#[cfg(windows)]
fn behind_it(_: &(dyn std::error::Error + Send + Sync + 'static)) -> &'static str {
    "an error of Windows"
}

#[cfg(not(windows))]
fn behind_it(error: &(dyn std::error::Error + Send + Sync + 'static)) -> &'static str {
    use secret_service::Error as E;
    match error.downcast_ref::<E>() {
        Some(E::Crypto(_)) => "Crypto",
        Some(E::Zbus(error)) => of_the_bus(error),
        Some(E::ZbusFdo(error)) => of_its_own(error),
        Some(E::Locked) => "Locked",
        Some(E::NoResult) => "NoResult",
        Some(E::Prompt) => "Prompt",
        Some(E::PromptDisconnected) => "PromptDisconnected",
        Some(E::Unavailable) => "Unavailable",
        Some(_) => "another error of the service",
        None => "an unknown error",
    }
}

#[cfg(not(windows))]
fn of_the_bus(error: &zbus::Error) -> &'static str {
    use zbus::Error as E;
    match error {
        E::FDO(error) => of_its_own(error),
        E::MethodError(name, ..) => known(name.as_str()),
        E::InputOutput(error) => of_the_system(error.kind()),
        E::Address(_) => "zbus Address",
        E::Handshake(_) => "zbus Handshake",
        E::InvalidReply => "zbus InvalidReply",
        E::MissingField => "zbus MissingField",
        E::InterfaceNotFound => "zbus InterfaceNotFound",
        E::Failure(_) => "zbus Failure",
        _ => "another error of zbus",
    }
}

#[cfg(not(windows))]
fn of_its_own(error: &zbus::fdo::Error) -> &'static str {
    use zbus::DBusError as _;
    match error {
        zbus::fdo::Error::ZBus(error) => of_the_bus(error),
        error => known(error.name().as_str()),
    }
}

/// The name of an answer. Whoever answers chooses it, so one that isn't known is not repeated.
#[cfg(not(windows))]
fn known(name: &str) -> &'static str {
    const NAMES: [&str; 27] = [
        "org.freedesktop.DBus.Error.Failed",
        "org.freedesktop.DBus.Error.NoMemory",
        "org.freedesktop.DBus.Error.ServiceUnknown",
        "org.freedesktop.DBus.Error.NameHasNoOwner",
        "org.freedesktop.DBus.Error.NoReply",
        "org.freedesktop.DBus.Error.IOError",
        "org.freedesktop.DBus.Error.LimitsExceeded",
        "org.freedesktop.DBus.Error.AccessDenied",
        "org.freedesktop.DBus.Error.AuthFailed",
        "org.freedesktop.DBus.Error.NoServer",
        "org.freedesktop.DBus.Error.Timeout",
        "org.freedesktop.DBus.Error.TimedOut",
        "org.freedesktop.DBus.Error.Disconnected",
        "org.freedesktop.DBus.Error.InvalidArgs",
        "org.freedesktop.DBus.Error.UnknownMethod",
        "org.freedesktop.DBus.Error.UnknownObject",
        "org.freedesktop.DBus.Error.UnknownInterface",
        "org.freedesktop.DBus.Error.UnknownProperty",
        "org.freedesktop.DBus.Error.Spawn.ExecFailed",
        "org.freedesktop.DBus.Error.Spawn.ForkFailed",
        "org.freedesktop.DBus.Error.Spawn.ChildExited",
        "org.freedesktop.DBus.Error.Spawn.ChildSignaled",
        "org.freedesktop.DBus.Error.Spawn.Failed",
        "org.freedesktop.DBus.Error.Spawn.ServiceNotFound",
        "org.freedesktop.Secret.Error.IsLocked",
        "org.freedesktop.Secret.Error.NoSession",
        "org.freedesktop.Secret.Error.NoSuchObject",
    ];
    NAMES.into_iter().find(|known| *known == name).unwrap_or("an answer with another name")
}

#[cfg(not(windows))]
fn of_the_system(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind as K;
    match kind {
        K::NotFound => "io NotFound",
        K::PermissionDenied => "io PermissionDenied",
        K::ConnectionRefused => "io ConnectionRefused",
        K::ConnectionReset => "io ConnectionReset",
        K::ConnectionAborted => "io ConnectionAborted",
        K::NotConnected => "io NotConnected",
        K::BrokenPipe => "io BrokenPipe",
        K::WouldBlock => "io WouldBlock",
        K::TimedOut => "io TimedOut",
        K::UnexpectedEof => "io UnexpectedEof",
        K::Interrupted => "io Interrupted",
        K::OutOfMemory => "io OutOfMemory",
        _ => "another error of the system",
    }
}

#[cfg(all(test, not(windows)))]
#[allow(clippy::unwrap_used, reason = "a test may panic")]
mod tests {
    use secret_service::Error as Service;
    use zbus::{fdo, message::Message, names::OwnedErrorName};

    use super::*;

    // In two parts, so that nobody who looks for keys takes it for one.
    const SECRET: &str = concat!("sk-", "made-up-4f9a7c21be8d03");

    /// An answer with this name, whose text and contents are the secret.
    fn answer(name: &str) -> zbus::Error {
        let call = Message::method_call("/org/example", "Read").build(&()).unwrap();
        let answer = Message::error(&call.header(), name.to_owned()).build(&SECRET).unwrap();
        zbus::Error::MethodError(OwnedErrorName::try_from(name).unwrap(), Some(SECRET.into()), answer)
    }

    /// Everything that is written down, as the log of the program gets it.
    #[derive(Default)]
    struct Log(std::sync::Mutex<String>);

    struct Listener(std::sync::Arc<Log>);

    impl tracing::field::Visit for &Log {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            self.0.lock().unwrap().push_str(&format!(" {}={value:?}", field.name()));
        }
    }

    impl tracing::Subscriber for Listener {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            self.0.0.lock().unwrap().push_str(event.metadata().target());
            event.record(&mut &*self.0);
            self.0.0.lock().unwrap().push('\n');
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The library, the bus and the service can each put the secret into the text of an error.
    #[test]
    fn the_cause_is_written_down_and_never_the_secret() {
        let failed = |error: Service| Error::PlatformFailure(Box::new(error));
        let fdo = |error: fdo::Error| failed(Service::ZbusFdo(error));
        let text = || SECRET.to_owned();
        let bytes = || SECRET.as_bytes().to_vec();
        let other = || Box::new(std::io::Error::other(SECRET));
        let of_system = std::io::Error::new(std::io::ErrorKind::BrokenPipe, SECRET);
        let all = [
            (fdo(fdo::Error::NoReply(text())), "org.freedesktop.DBus.Error.NoReply"),
            (
                failed(Service::Zbus(zbus::Error::FDO(Box::new(fdo::Error::ServiceUnknown(text()))))),
                "org.freedesktop.DBus.Error.ServiceUnknown",
            ),
            (
                failed(Service::Zbus(answer("org.freedesktop.Secret.Error.NoSession"))),
                "org.freedesktop.Secret.Error.NoSession",
            ),
            (
                failed(Service::Zbus(answer(&format!("org.example.{}", SECRET.replace('-', "_"))))),
                "another name",
            ),
            (fdo(fdo::Error::ZBus(zbus::Error::Failure(text()))), "zbus Failure"),
            (failed(Service::Zbus(zbus::Error::Address(text()))), "zbus Address"),
            (failed(Service::Zbus(zbus::Error::InputOutput(of_system.into()))), "io BrokenPipe"),
            (failed(Service::Crypto("message decryption failed")), "Crypto"),
            (Error::NoStorageAccess(Box::new(Service::Locked)), "Locked"),
            (Error::PlatformFailure(other()), "an unknown error"),
            (Error::BadEncoding(bytes()), "BadEncoding"),
            (Error::BadDataFormat(bytes(), other()), "BadDataFormat"),
            (Error::BadStoreFormat(text()), "BadStoreFormat"),
            (Error::Invalid(text(), text()), "Invalid"),
            (Error::NotSupportedByStore(text()), "NotSupportedByStore"),
        ];
        for (error, wanted) in all {
            let log = std::sync::Arc::new(Log::default());
            let listener = Listener(std::sync::Arc::clone(&log));
            let said = tracing::subscriber::with_default(listener, || crate::keychain::words(error));
            let written = log.0.lock().unwrap().clone();
            assert!(written.starts_with("keychain") && written.contains(wanted), "{wanted}: {written}");
            for part in [SECRET, "4f9a7c21"] {
                assert!(!written.contains(part) && !said.contains(part), "{wanted}: {written} {said}");
            }
        }
    }
}
