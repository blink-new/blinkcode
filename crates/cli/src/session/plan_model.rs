//! The model that thinks in plan mode.

use super::{Draft, Ground, parts::look_for_new};

pub async fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let Some(named) = &ground.config.settings().plan_model else { return };
    let ready = draft.handles.switch.name_of(named).await;
    if let Ok(model) = &ready {
        let (_, client, there) = draft.handles.switch.providers.of(model);
        look_for_new(&client, there).await;
    }
    match ready.and_then(|model| draft.parts.catalog.find(&model)) {
        Ok(model) => draft.options.plan_model = Some(model),
        Err(why) => ground.notes.set_up(format!("`planModel` is not used. {why}")),
    }
}
