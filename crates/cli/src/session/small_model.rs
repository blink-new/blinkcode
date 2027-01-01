//! The model for small work beside the conversation, when somebody named one. Without a name it is one of the same maker
//! at the same provider, which is found when it is needed.

use super::{Draft, Ground, parts::look_for_new};

pub async fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let settings = ground.config.settings();
    // Nothing else asks it, and its provider need not be made ready for nothing.
    let is_wanted = ground.attended && settings.prompt_suggestions != Some(false);
    let Some(named) = settings.small_model.as_ref().filter(|_| is_wanted) else { return };
    let ready = draft.handles.switch.name_of(named).await;
    if let Ok(model) = &ready {
        let (_, client, there) = draft.handles.switch.providers.of(model);
        look_for_new(&client, there).await;
    }
    let found = ready.and_then(|model| draft.parts.catalog.find(&model));
    if let Err(why) = &found {
        ground.notes.set_up(format!("`smallModel` is not used. {why}"));
    }
    // One that can't be used is never replaced by another one: they chose who reads their words.
    draft.handles.small.set(found.ok()).ok();
}
