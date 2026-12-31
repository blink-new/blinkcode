//! The model that thinks in plan mode.

use super::{Draft, Ground};

pub async fn add(ground: &Ground<'_>, draft: &mut Draft) {
    let Some(named) = &ground.config.settings().plan_model else { return };
    let ready = draft.handles.switch.name_of(named).await;
    match ready.and_then(|model| draft.parts.catalog.find(&model)) {
        Ok(model) => draft.options.plan_model = Some(model),
        Err(why) => ground.notes.add(format!("`planModel` is not used. {why}")),
    }
}
