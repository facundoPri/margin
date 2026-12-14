//! Updates through Sparkle 2, only when the user picks "Check for Updates…".
//!
//! Nothing runs at launch: the bundled `Sparkle.framework` is loaded and its
//! updater started on the first check, and Info.plist turns automatic checks,
//! automatic installs and system profiling off (`scripts/bundle.sh`). Sparkle
//! owns the whole session (checking, no update, error, download with cancel,
//! install and relaunch) and its single flight: the menu item is enabled
//! while `canCheckForUpdates`, and a click with an update window open brings
//! that window forward.
//!
//! Pre-releases (`X.Y.Z-beta.N`) are published to Sparkle's `beta` channel: a
//! beta build is offered betas and stable releases, a stable build only
//! stable releases.

pub use imp::{can_check, check_for_updates, is_bundled};

/// The Sparkle channels a build may update from, beyond the default one.
pub fn allowed_channels(short_version: &str) -> &'static [&'static str] {
    if short_version.contains('-') {
        &["beta"]
    } else {
        &[]
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::cell::OnceCell;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, NSObject};
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSObjectProtocol, NSSet, NSString, ns_string};

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and the delegate
        // does not implement `Drop`.
        #[unsafe(super = NSObject)]
        #[thread_kind = MainThreadOnly]
        struct UpdaterDelegate;

        unsafe impl NSObjectProtocol for UpdaterDelegate {}

        impl UpdaterDelegate {
            // SAFETY: `SPUUpdaterDelegate` declares
            // `- (NSSet<NSString *> *)allowedChannelsForUpdater:(SPUUpdater *)updater`.
            #[unsafe(method_id(allowedChannelsForUpdater:))]
            fn allowed_channels_for_updater(&self, _updater: &AnyObject) -> Retained<NSSet<NSString>> {
                let version = NSBundle::mainBundle()
                    .objectForInfoDictionaryKey(ns_string!("CFBundleShortVersionString"))
                    .and_then(|value| value.downcast::<NSString>().ok())
                    .map(|value| value.to_string())
                    .unwrap_or_default();
                let channels: Vec<_> = super::allowed_channels(&version)
                    .iter()
                    .map(|channel| NSString::from_str(channel))
                    .collect();
                NSSet::from_retained_slice(&channels)
            }
        }
    );

    /// A started `SPUStandardUpdaterController`, its `SPUUpdater` and the
    /// delegate (which the controller holds weakly).
    struct Sparkle {
        controller: Retained<AnyObject>,
        updater: Retained<AnyObject>,
        _delegate: Retained<UpdaterDelegate>,
    }

    thread_local! {
        /// Set by the first check; `None` inside when Sparkle failed to load.
        static SPARKLE: OnceCell<Option<Sparkle>> = const { OnceCell::new() };
    }

    fn framework_path() -> Option<String> {
        let frameworks = NSBundle::mainBundle().privateFrameworksPath()?;
        Some(format!("{frameworks}/Sparkle.framework"))
    }

    /// Whether this is a bundle built with Sparkle and a feed (not `cargo
    /// run`), so the menu offers "Check for Updates…". Loads nothing.
    pub fn is_bundled() -> bool {
        NSBundle::mainBundle()
            .objectForInfoDictionaryKey(ns_string!("SUFeedURL"))
            .is_some()
            && framework_path()
                .is_some_and(|path| std::path::Path::new(&path).join("Sparkle").exists())
    }

    /// Menu validation: Sparkle's `canCheckForUpdates` once loaded (off while
    /// a check is in flight).
    pub fn can_check() -> bool {
        SPARKLE.with(|sparkle| match sparkle.get() {
            // SAFETY: `SPUUpdater` has `@property (readonly) BOOL canCheckForUpdates`.
            Some(Some(sparkle)) => unsafe { msg_send![&*sparkle.updater, canCheckForUpdates] },
            Some(None) => false,
            None => true,
        })
    }

    /// Starts a user-initiated check, loading Sparkle on first use.
    pub fn check_for_updates() {
        SPARKLE.with(|sparkle| {
            let Some(sparkle) = sparkle.get_or_init(load) else {
                return;
            };
            // SAFETY: `SPUStandardUpdaterController` has
            // `- (IBAction)checkForUpdates:(nullable id)sender`, which does
            // nothing while `canCheckForUpdates` is NO.
            unsafe {
                let _: () = msg_send![&*sparkle.controller, checkForUpdates: None::<&AnyObject>];
            }
        });
    }

    /// Loads the bundled framework and starts its updater. Sparkle reports a
    /// misconfigured bundle (feed, key) in its own alert.
    fn load() -> Option<Sparkle> {
        let mtm = MainThreadMarker::new()?;
        let path = NSString::from_str(&framework_path()?);
        let bundle = NSBundle::bundleWithPath(&path)?;
        // SAFETY: loading Sparkle runs its initializers, on the main thread
        // (menu actions are delivered there).
        if let Err(err) = unsafe { bundle.loadAndReturnError() } {
            eprintln!("margin: cannot load Sparkle: {err}");
            return None;
        }
        let class = AnyClass::get(c"SPUStandardUpdaterController")?;
        let delegate = UpdaterDelegate::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's designated initializer.
        let delegate: Retained<UpdaterDelegate> = unsafe { msg_send![super(delegate), init] };
        // SAFETY: `SPUStandardUpdaterController` declares
        // `- (instancetype)initWithStartingUpdater:(BOOL)startUpdater updaterDelegate:(nullable id<SPUUpdaterDelegate>)updaterDelegate userDriverDelegate:(nullable id<SPUStandardUserDriverDelegate>)userDriverDelegate`
        // and `@property (readonly) SPUUpdater *updater`.
        unsafe {
            let controller: Retained<AnyObject> = msg_send![
                msg_send![class, alloc],
                initWithStartingUpdater: true,
                updaterDelegate: &*delegate,
                userDriverDelegate: None::<&AnyObject>,
            ];
            let updater: Retained<AnyObject> = msg_send![&*controller, updater];
            Some(Sparkle {
                controller,
                updater,
                _delegate: delegate,
            })
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    pub fn is_bundled() -> bool {
        false
    }

    pub fn can_check() -> bool {
        false
    }

    pub fn check_for_updates() {}
}

#[cfg(test)]
mod tests {
    use super::allowed_channels;

    #[test]
    fn only_betas_are_offered_betas() {
        assert_eq!(allowed_channels("0.4.0-beta.1"), ["beta"]);
        assert!(allowed_channels("0.4.0").is_empty());
    }
}
