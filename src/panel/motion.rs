//! Whether the desktop asks for less motion. The panel does without any of
//! GPUI Kit's whatever it says (see `app::run`), so this is only for the
//! ships that turn on the map.

/// Say whether it does, once it's known and whenever it changes. A desktop
/// that can't tell doesn't ask for it.
#[cfg(target_os = "linux")]
pub async fn watch(mut tell: impl FnMut(bool)) {
    use ashpd::desktop::settings::{ReducedMotion, Settings};
    use futures::StreamExt as _;

    let less = |asked| matches!(asked, ReducedMotion::ReducedMotion);
    let Ok(settings) = Settings::new().await else {
        return tell(false);
    };
    tell(settings.reduced_motion().await.is_ok_and(less));
    let Ok(mut changes) = settings.receive_reduced_motion_changed().await else {
        return;
    };
    while let Some(asked) = changes.next().await {
        tell(less(asked));
    }
}

#[cfg(not(target_os = "linux"))]
pub async fn watch(mut tell: impl FnMut(bool)) {
    tell(false);
}
