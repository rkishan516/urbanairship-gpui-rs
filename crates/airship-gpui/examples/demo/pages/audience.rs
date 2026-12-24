//! Tags, attributes and subscription lists, of the channel or of the contact.

use std::collections::BTreeSet;

use airship_gpui::{
    Airship, AirshipExt, AttributeEditor, AttributeValue, Result, Scope, TagEditor,
    ui::{Button, TextInput},
};
use gpui::{
    ClickEvent, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div,
};

use crate::{
    backend::World,
    inspector::Inspector,
    journal::{attempt, complain, tell},
    kit::{self, Palette},
};

#[derive(Clone, Copy, PartialEq)]
enum Whose {
    Channel,
    Contact,
}

pub struct Audience {
    whose: Whose,
    named_user: Entity<TextInput>,
    tag_group: Entity<TextInput>,
    tags: Entity<TextInput>,
    attribute: Entity<TextInput>,
    value: Entity<TextInput>,
    list: Entity<TextInput>,
    scope: Scope,
    /// What the SDK says the user is subscribed to.
    lists: SharedString,
}

const SCOPES: [(Scope, &str); 4] = [
    (Scope::App, "App"),
    (Scope::Web, "Web"),
    (Scope::Email, "Email"),
    (Scope::Sms, "SMS"),
];

impl Audience {
    pub fn channel(
        inspector: &Entity<Inspector>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(Whose::Channel, inspector, window, cx)
    }

    pub fn contact(
        inspector: &Entity<Inspector>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new(Whose::Contact, inspector, window, cx)
    }

    fn new(
        whose: Whose,
        inspector: &Entity<Inspector>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // A request may have changed what the server has.
        cx.observe(inspector, |_, _, cx| cx.notify()).detach();
        let airship = cx.airship().clone();
        kit::follow(airship.channel().created(), cx);
        kit::follow(airship.contact().changes(), cx);
        kit::follow(airship.channel().opt_in_changes(), cx);
        let (list, group) = match whose {
            Whose::Channel => ("sailing_delays", "trips"),
            Whose::Contact => ("fare_deals", "loyalty"),
        };
        Self {
            whose,
            named_user: kit::input("Named user", "ada", window, cx),
            tag_group: kit::input("Tag group", group, window, cx),
            tags: kit::input("Tags, separated by commas", "ferry, night", window, cx),
            attribute: kit::input("Attribute", "home_port", window, cx),
            value: kit::input("Value", "Skagen", window, cx),
            list: kit::input("Subscription list", list, window, cx),
            scope: Scope::Web,
            lists: "Not looked up yet".into(),
        }
    }

    fn edit_tags(
        &mut self,
        done: &str,
        edit: impl FnOnce(TagEditor, &str, BTreeSet<String>) -> TagEditor,
        cx: &mut Context<Self>,
    ) {
        let airship = cx.airship();
        let editor = match self.whose {
            Whose::Channel => airship.channel().edit_tags(),
            Whose::Contact => airship.contact().edit_tags(),
        };
        let tags = self.tags.read(cx).text().split(',');
        let tags = tags.map(str::trim).filter(|it| !it.is_empty());
        let tags = tags.map(str::to_owned).collect();
        let result = edit(editor, self.tag_group.read(cx).text(), tags).apply();
        tell(done, result, cx);
        cx.notify();
    }

    fn edit_attribute(
        &mut self,
        done: &str,
        edit: impl FnOnce(AttributeEditor, &str, AttributeValue) -> AttributeEditor,
        cx: &mut Context<Self>,
    ) {
        let airship = cx.airship();
        let editor = match self.whose {
            Whose::Channel => airship.channel().edit_attributes(),
            Whose::Contact => airship.contact().edit_attributes(),
        };
        let value = self.value.read(cx).text();
        let value = value
            .parse()
            .map_or_else(|_| AttributeValue::from(value), AttributeValue::Number);
        let result = edit(editor, self.attribute.read(cx).text(), value).apply();
        tell(done, result, cx);
        cx.notify();
    }

    fn subscribe(&mut self, is_wanted: bool, cx: &mut Context<Self>) {
        let list = self.list.read(cx).text();
        let airship = cx.airship();
        let result = match self.whose {
            Whose::Channel => {
                let editor = airship.channel().subscriptions().edit();
                if is_wanted {
                    editor.subscribe(list).apply()
                } else {
                    editor.unsubscribe(list).apply()
                }
            }
            Whose::Contact => {
                let editor = airship.contact().subscriptions().edit();
                if is_wanted {
                    editor.subscribe(list, self.scope).apply()
                } else {
                    editor.unsubscribe(list, self.scope).apply()
                }
            }
        };
        let done = if is_wanted {
            "Subscribed"
        } else {
            "Unsubscribed"
        };
        tell(done, result, cx);
        self.look_up_lists(cx);
    }

    fn look_up_lists(&mut self, cx: &mut Context<Self>) {
        let (airship, whose) = (cx.airship().clone(), self.whose);
        cx.spawn(async move |this, cx| {
            let lists = lists(airship, whose).await;
            let shown = this.update(cx, |this, cx| {
                match lists {
                    Ok(lists) if lists.is_empty() => this.lists = "None".into(),
                    Ok(lists) => this.lists = lists.join(", ").into(),
                    Err(error) => complain(error, cx),
                }
                cx.notify();
            });
            // The window is closed.
            drop(shown);
        })
        .detach();
    }

    fn act(
        label: &'static str,
        palette: Palette,
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> Button {
        let click =
            move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                run(this, cx);
            };
        kit::button(label, palette).on_click(cx.listener(click))
    }

    fn who(&self, palette: Palette, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let airship = cx.airship();
        let or_none = |id: Option<String>| id.unwrap_or_else(|| "None yet".into());
        match self.whose {
            Whose::Channel => {
                let id = or_none(airship.channel().id().map(|id| id.to_string()));
                let opted_in = if airship.channel().is_opted_in() {
                    "Yes"
                } else {
                    "No"
                };
                let device_tags = airship.channel().device_tags();
                let device_tags = if device_tags.is_empty() {
                    "None".into()
                } else {
                    Vec::from_iter(device_tags).join(", ")
                };
                kit::section("This channel", "One installation of the app.", palette)
                    .child(kit::fact("Channel ID", id, palette))
                    .child(kit::fact("Gets notifications", opted_in, palette))
                    .child(kit::fact("Tags of the device", device_tags, palette))
                    .child(
                        kit::row().child(Self::act("Register again", palette, cx, |_, cx| {
                            let airship = cx.airship().clone();
                            let register = async move { airship.register().await };
                            attempt("The channel is registered", register, cx);
                        })),
                    )
            }
            Whose::Contact => {
                let id = or_none(airship.contact().id().map(|id| id.to_string()));
                let user = airship.contact().named_user_id().map(|id| id.to_string());
                let user = user.unwrap_or_else(|| "Nobody, the contact is anonymous".into());
                let hint = "The person, on all devices.";
                kit::section("This contact", hint, palette)
                    .child(kit::fact("Contact ID", id, palette))
                    .child(kit::fact("Signed in as", user, palette))
                    .child(
                        kit::row()
                            .child(kit::field("Named user", &self.named_user, window, cx))
                            .child(Self::act("Identify", palette, cx, |this, cx| {
                                let contact = cx.airship().contact().clone();
                                let user = this.named_user.read(cx).text().to_owned();
                                let done = format!("Signed in as {user}");
                                let identify = async move { contact.identify(&user).await };
                                attempt(done, identify, cx);
                            }))
                            .child(Self::act("Reset", palette, cx, |_, cx| {
                                let contact = cx.airship().contact().clone();
                                let reset = async move { contact.reset().await };
                                attempt("The contact is anonymous again", reset, cx);
                            })),
                    )
            }
        }
    }

    fn lists(&self, palette: Palette, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let hint = "What the user wants to hear about.";
        let scopes = (self.whose == Whose::Contact).then(|| {
            div().flex().gap_4().children(SCOPES.map(|(scope, name)| {
                kit::radio(name, self.scope == scope, palette).on_change(cx.listener(
                    move |this, _: &bool, _, cx| {
                        this.scope = scope;
                        cx.notify();
                    },
                ))
            }))
        });
        kit::section("Subscription lists", hint, palette)
            .child(
                kit::row()
                    .child(kit::field("Subscription list", &self.list, window, cx))
                    .child(Self::act("Subscribe", palette, cx, |this, cx| {
                        this.subscribe(true, cx);
                    }))
                    .child(Self::act("Unsubscribe", palette, cx, |this, cx| {
                        this.subscribe(false, cx);
                    }))
                    .child(Self::act("Look up", palette, cx, Self::look_up_lists)),
            )
            .children(scopes)
            .child(kit::fact("Subscribed to", self.lists.clone(), palette))
    }

    /// The record that the mock server keeps.
    fn record(&self, cx: &Context<Self>) -> Option<String> {
        let server = cx.global::<World>().server.as_ref()?;
        let airship = cx.airship();
        let record = match self.whose {
            Whose::Channel => {
                let channel = server.channel(airship.channel().id()?.as_str())?;
                serde_json::json!({
                    "tags": channel.tags,
                    "attributes": channel.attributes,
                    "subscription_lists": channel.subscription_lists,
                })
            }
            Whose::Contact => {
                let contact = server.contact(airship.contact().id()?.as_str())?;
                serde_json::json!({
                    "tags": contact.tags,
                    "attributes": contact.attributes,
                    "subscription_lists": contact.subscription_lists,
                    "channels": contact.channels,
                })
            }
        };
        Some(format!("{record:#}"))
    }
}

async fn lists(airship: Airship, whose: Whose) -> Result<Vec<String>> {
    match whose {
        Whose::Channel => airship.channel().subscriptions().list().await,
        Whose::Contact => {
            let lists = airship.contact().subscriptions().list().await?;
            let lists = lists.into_iter().map(|(list, scopes)| {
                let scopes: Vec<_> = scopes.into_iter().map(Scope::as_str).collect();
                format!("{list} ({})", scopes.join(", "))
            });
            Ok(lists.collect())
        }
    }
}

impl Render for Audience {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::of(window);
        let tags = kit::section("Tags", "Words to select an audience by.", palette).child(
            kit::row()
                .child(kit::field("Tag group", &self.tag_group, window, cx))
                .child(kit::field(
                    "Tags, separated by commas",
                    &self.tags,
                    window,
                    cx,
                ))
                .child(Self::act("Add tags", palette, cx, |this, cx| {
                    let add = |editor: TagEditor, group: &str, tags| editor.add(group, tags);
                    this.edit_tags("Tags added", add, cx);
                }))
                .child(Self::act("Remove tags", palette, cx, |this, cx| {
                    let remove = |editor: TagEditor, group: &str, tags| editor.remove(group, tags);
                    this.edit_tags("Tags removed", remove, cx);
                }))
                .child(Self::act("Replace tags", palette, cx, |this, cx| {
                    let set = |editor: TagEditor, group: &str, tags| editor.set(group, tags);
                    this.edit_tags("Tags replaced", set, cx);
                })),
        );
        let hint = "Facts for audiences and for personal texts. A number is sent as one.";
        let attributes = kit::section("Attributes", hint, palette).child(
            kit::row()
                .child(kit::field("Attribute", &self.attribute, window, cx))
                .child(kit::field("Value", &self.value, window, cx))
                .child(Self::act("Set attribute", palette, cx, |this, cx| {
                    let set = |editor: AttributeEditor, name: &str, value| editor.set(name, value);
                    this.edit_attribute("Attribute set", set, cx);
                }))
                .child(Self::act("Remove attribute", palette, cx, |this, cx| {
                    let remove = |editor: AttributeEditor, name: &str, _| editor.remove(name);
                    this.edit_attribute("Attribute removed", remove, cx);
                })),
        );
        let record = self.record(cx).map(|record| {
            let hint = "Edits arrive a moment after you make them.";
            kit::section("On the server", hint, palette).child(kit::code(record, palette))
        });
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.who(palette, window, cx))
            .child(tags)
            .child(attributes)
            .child(self.lists(palette, window, cx))
            .children(record)
    }
}
