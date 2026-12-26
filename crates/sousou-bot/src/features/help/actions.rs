use sousou_core::action::{
    ActionBindingMode,
    ActionDef, ActionEffect, ActionInputSchema, ActionOutputContract, ActionOutputKind,
};
use sousou_core::ids::ActionId;
use crate::actions::{ActionEnv, ActionFuture, ActionInput, ActionRegistry};
pub const TUTORIAL_SEARCH_MOVIE_ID: &str = "help.tutorial.search_movie";
pub fn register(registry: &mut ActionRegistry) { registry.register(def(), search_movie); }
fn def() -> ActionDef {
    ActionDef {
        id: ActionId::new(TUTORIAL_SEARCH_MOVIE_ID), title: "搜索教程：电影".into(), description: String::new(),
        input: ActionInputSchema::default(),
        output: ActionOutputContract { kind: ActionOutputKind::Page, fields: vec![] },
        effect: ActionEffect::Read,
        binding_mode: ActionBindingMode::Direct,
    }
}
fn search_movie<'a>(env: &'a ActionEnv<'a>, _input: ActionInput) -> ActionFuture<'a> {
    Box::pin(async move { crate::features::search::actions::search_page_outcome(env, "电影").await })
}
