//! The actions the SDK brings along.

use airship_analytics::Analytics;
use airship_core::{Permission, PermissionsManager, Result};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{ActionContext, parse};
use crate::{
    audience::{Audience, AudienceChange},
    navigation::Links,
    schedules::{LandingScene, LocalSchedules},
};

/// The product a scene opened as a landing page is billed as.
pub(crate) const SCENE_PAGE_PRODUCT: &str = "scene_page";

pub(crate) struct BuiltIns {
    pub audience: Audience,
    pub analytics: Analytics,
    pub permissions: PermissionsManager,
    pub links: Links,
    pub schedules: LocalSchedules,
}

impl BuiltIns {
    /// `None` when there is no action with this name.
    pub async fn run(
        &self,
        name: &str,
        value: &Value,
        context: &ActionContext,
    ) -> Option<Result<()>> {
        Some(match name {
            "add_tags_action" => self.change_audience(parse::tags(value, true)),
            "remove_tags_action" => self.change_audience(parse::tags(value, false)),
            "tag_action" => self.change_audience(parse::tag_changes(value)),
            "modify_attributes_action" => self.change_audience(parse::attributes(value)),
            "edit_subscription_list_action" => self.change_audience(parse::subscriptions(value)),
            "add_custom_event_action" => self.track(value).await,
            "open_external_url_action" | "deep_link_action" | "landing_page_action" => {
                self.open(value, context).await
            }
            "share_action" => self.share(value, context).await,
            "clipboard_action" => self.copy(value, context).await,
            "enable_feature" => self.enable_feature(value, context).await,
            "prompt_permission_action" => self.prompt_permission(value, context).await,
            "open_preference_center_action" => self.open_preference_center(value).await,
            "schedule_actions" => self.schedule(value),
            "cancel_scheduled_actions" => {
                parse::cancellation(value).and_then(|which| self.schedules.cancel(&which))
            }
            "scene_action" => self.show_scene(value),
            _ => return None,
        })
    }

    fn change_audience(&self, changes: Result<Vec<AudienceChange>>) -> Result<()> {
        self.audience.apply(changes?)
    }

    async fn track(&self, value: &Value) -> Result<()> {
        let event = parse::custom_event(value)?;
        self.analytics.track(event).await.map(drop)
    }

    async fn open(&self, value: &Value, context: &ActionContext) -> Result<()> {
        let url = parse::text_or_field(value, "url")?;
        self.links.open(url, context.is_user_interaction()).await
    }

    async fn share(&self, value: &Value, context: &ActionContext) -> Result<()> {
        context.require_user_interaction()?;
        let text = parse::text_or_field(value, "text")?;
        self.links.host().share_text(text).await
    }

    async fn copy(&self, value: &Value, context: &ActionContext) -> Result<()> {
        context.require_user_interaction()?;
        let text = parse::text_or_field(value, "text")?;
        self.links.host().copy_text(text).await
    }

    async fn enable_feature(&self, value: &Value, context: &ActionContext) -> Result<()> {
        let permission = parse::feature_permission(value)?;
        self.request(permission, true, context).await;
        Ok(())
    }

    async fn prompt_permission(&self, value: &Value, context: &ActionContext) -> Result<()> {
        let (permission, enable_usage) = parse::permission_prompt(value)?;
        self.request(permission, enable_usage, context).await;
        Ok(())
    }

    async fn request(&self, permission: Permission, enable_usage: bool, context: &ActionContext) {
        // As on the web, a scene does not tell its own requests from those of the user.
        let is_user_interaction = context.is_user_interaction() || context.scene.is_some();
        let change = self
            .permissions
            .request_permission(permission, is_user_interaction, enable_usage)
            .await;
        if let Some(scene) = &context.scene {
            let body = json!({
                "permission": change.permission,
                "starting_permission_status": change.before,
                "ending_permission_status": change.status,
            });
            scene
                .reporter
                .scene_reported("in_app_permission_result", body, scene.layout.clone());
        }
    }

    async fn open_preference_center(&self, value: &Value) -> Result<()> {
        let id = parse::text_or_field(value, "preference_center_id")?;
        self.links.host().open_preference_center(id).await
    }

    fn schedule(&self, value: &Value) -> Result<()> {
        let mut schedule = parse::object(value, "schedule")?.clone();
        if !schedule.contains_key("type") {
            schedule.insert("type".into(), "actions".into());
        }
        self.schedules.add(schedule.into()).map(drop)
    }

    fn show_scene(&self, value: &Value) -> Result<()> {
        let scene = parse::scene(value)?;
        let product = value["product_id"].as_str().unwrap_or(SCENE_PAGE_PRODUCT);
        let scene = LandingScene {
            id: Uuid::new_v4().to_string(),
            layout: scene.layout,
            reporting_context: scene.reporting_context,
            product_id: Some(product.to_owned()),
            is_from_push: false,
        };
        self.schedules.show_scene(scene).map(drop)
    }
}
