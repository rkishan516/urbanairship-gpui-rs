//! Ready-made custom events that Airship dashboards understand.
//!
//! ```
//! use airship_analytics::templates::retail::{self, Product};
//!
//! let event = retail::purchased(Product {
//!     id: Some("12345".into()),
//!     new_item: Some(true),
//!     ..Default::default()
//! })
//! .value(99.99)
//! .transaction_id("13579");
//! assert!(event.validate().is_ok());
//! ```

use serde::Serialize;
use serde_json::{Map, Value};

fn to_map(properties: &impl Serialize) -> Map<String, Value> {
    match serde_json::to_value(properties) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Account events.
pub mod account {
    use super::*;
    use crate::custom_event::{CustomEvent, Template};

    const TEMPLATE: Template = Template {
        counts_toward_lifetime_value: true,
        boolean_property: None,
        date_property: None,
    };

    #[derive(Debug, Clone, Default, PartialEq, Serialize)]
    pub struct Account {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub category: Option<String>,
    }

    /// `registered_account`
    pub fn registered(account: Account) -> CustomEvent {
        CustomEvent::from_template("registered_account", TEMPLATE, to_map(&account))
    }
}

/// Events about articles, videos and other content.
pub mod media {
    use super::*;
    use crate::custom_event::{CustomEvent, Template};

    const TEMPLATE: Template = Template {
        counts_toward_lifetime_value: true,
        boolean_property: Some("feature"),
        date_property: Some("published_date"),
    };

    #[derive(Debug, Clone, Default, PartialEq, Serialize)]
    pub struct Content {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub category: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub identifier: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub description: Option<String>,
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        pub content_type: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub author: Option<String>,
        /// Whether the content is featured.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub feature: Option<bool>,
        /// ISO 8601, with or without a time.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub published_date: Option<String>,
    }

    fn event(name: &str, content: &Content) -> CustomEvent {
        CustomEvent::from_template(name, TEMPLATE, to_map(content))
    }

    /// `browsed_content`
    pub fn browsed(content: Content) -> CustomEvent {
        event("browsed_content", &content)
    }

    /// `consumed_content`
    pub fn consumed(content: Content) -> CustomEvent {
        event("consumed_content", &content)
    }

    /// `starred_content`
    pub fn starred(content: Content) -> CustomEvent {
        event("starred_content", &content)
    }

    /// `shared_content`, for example from `facebook` through `social`.
    pub fn shared(
        source: impl Into<String>,
        medium: impl Into<String>,
        content: Content,
    ) -> CustomEvent {
        event("shared_content", &content)
            .property("source", source.into())
            .property("medium", medium.into())
    }
}

/// Events about products.
pub mod retail {
    use super::*;
    use crate::custom_event::{CustomEvent, Template};

    const TEMPLATE: Template = Template {
        counts_toward_lifetime_value: false,
        boolean_property: Some("new_item"),
        date_property: None,
    };

    #[derive(Debug, Clone, Default, PartialEq, Serialize)]
    pub struct Product {
        #[serde(skip_serializing_if = "Option::is_none")]
        pub id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub category: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub description: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub brand: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub new_item: Option<bool>,
    }

    fn event(name: &str, product: &Product) -> CustomEvent {
        CustomEvent::from_template(name, TEMPLATE, to_map(product))
    }

    /// `browsed`
    pub fn browsed(product: Product) -> CustomEvent {
        event("browsed", &product)
    }

    /// `added_to_cart`
    pub fn added_to_cart(product: Product) -> CustomEvent {
        event("added_to_cart", &product)
    }

    /// `purchased`
    pub fn purchased(product: Product) -> CustomEvent {
        let template = Template {
            counts_toward_lifetime_value: true,
            ..TEMPLATE
        };
        CustomEvent::from_template("purchased", template, to_map(&product))
    }

    /// `starred_product`
    pub fn starred(product: Product) -> CustomEvent {
        event("starred_product", &product)
    }

    /// `shared_product`, for example from `facebook` through `social`.
    pub fn shared(
        source: impl Into<String>,
        medium: impl Into<String>,
        product: Product,
    ) -> CustomEvent {
        event("shared_product", &product)
            .property("source", source.into())
            .property("medium", medium.into())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{
        account::{self, Account},
        media::{self, Content},
        retail::{self, Product},
    };
    use crate::CustomEvent;

    fn sent(event: CustomEvent) -> (String, Value) {
        event.validate().expect("event is valid");
        let mut data = event.data(None);
        (
            data["event_name"].as_str().unwrap().to_owned(),
            data.remove("properties").unwrap(),
        )
    }

    fn named(name: &str, properties: Value) -> (String, Value) {
        (name.to_owned(), properties)
    }

    #[test]
    fn account_registration() {
        let account = Account {
            category: Some("premium".into()),
        };
        assert_eq!(
            sent(account::registered(account.clone())),
            named("registered_account", json!({"category": "premium"}))
        );
        assert_eq!(
            sent(account::registered(account).value(9.99)),
            named(
                "registered_account",
                json!({"category": "premium", "ltv": true})
            )
        );
        assert_eq!(
            sent(account::registered(Account::default()).value(0.0)),
            named("registered_account", json!({}))
        );
    }

    #[test]
    fn media_events_share_their_properties() {
        let content = Content {
            category: Some("entertainment".into()),
            identifier: Some("12322".into()),
            description: Some("news".into()),
            content_type: Some("video".into()),
            author: Some("UA".into()),
            feature: Some(true),
            published_date: Some("2017-10-13T17:47:09".into()),
        };
        let expected = json!({
            "category": "entertainment", "identifier": "12322", "description": "news",
            "type": "video", "author": "UA", "feature": true,
            "published_date": "2017-10-13T17:47:09",
        });
        for (event, name) in [
            (media::browsed(content.clone()), "browsed_content"),
            (media::consumed(content.clone()), "consumed_content"),
            (media::starred(content), "starred_content"),
        ] {
            assert_eq!(sent(event), named(name, expected.clone()));
        }
        assert_eq!(
            sent(media::shared("facebook", "social", Content::default()).value(1.0)),
            named(
                "shared_content",
                json!({"source": "facebook", "medium": "social", "ltv": true})
            )
        );
    }

    #[test]
    fn media_dates_and_flags_are_checked() {
        let dated = |date: &str| {
            media::browsed(Content {
                published_date: Some(date.into()),
                ..Default::default()
            })
            .validate()
        };
        assert!(dated("2017-06-23").is_ok());
        assert!(dated("2017-06-23T21:30:00Z").is_ok());
        assert!(dated("June 23rd").is_err());
        let event = media::browsed(Content::default()).property("feature", "yes");
        assert!(event.validate().is_err());
    }

    #[test]
    fn retail_events_count_lifetime_value_only_when_purchased() {
        let product = Product {
            id: Some("12345".into()),
            category: Some("shoes".into()),
            description: Some("Low top".into()),
            brand: Some("SpecialBrand".into()),
            new_item: Some(true),
        };
        let expected = json!({
            "id": "12345", "category": "shoes", "description": "Low top",
            "brand": "SpecialBrand", "new_item": true,
        });
        for (event, name) in [
            (retail::browsed(product.clone()), "browsed"),
            (retail::added_to_cart(product.clone()), "added_to_cart"),
            (retail::starred(product.clone()), "starred_product"),
        ] {
            assert_eq!(sent(event.value(99.99)), named(name, expected.clone()));
        }
        let mut purchased = expected;
        purchased["ltv"] = true.into();
        assert_eq!(
            sent(retail::purchased(product).value(99.99)),
            named("purchased", purchased)
        );
        assert_eq!(
            sent(retail::shared("facebook", "social", Product::default()).value(1.0)),
            named(
                "shared_product",
                json!({"source": "facebook", "medium": "social"})
            )
        );
        let event = retail::browsed(Product::default()).property("new_item", 1);
        assert!(event.validate().is_err());
    }
}
