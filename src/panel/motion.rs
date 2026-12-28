//! Whether the desktop asks for less motion. The panel does without any of
//! GPUI Kit's whatever it says (see `app::run`), so this is only for what
//! moves to say something: docs/design.md, "No decorative motion".

use gpui::{App, Global};

struct Less(bool);

impl Global for Less {}

/// Keep up with it for as long as the panel runs, for [`is_less`].
pub fn follow(cx: &mut App) {
    cx.spawn(async move |cx| {
        watch(|less| cx.update(|cx| cx.set_global(Less(less)))).await;
    })
    .detach();
}

/// Whether it does. Until that's known, nothing moves.
pub fn is_less(cx: &App) -> bool {
    cx.try_global::<Less>().is_none_or(|less| less.0)
}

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
