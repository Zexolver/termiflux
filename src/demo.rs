//! `TERMIFLUX_DEMO=1`: made-up servers, direct messages and conversations, with no account and
//! no network, to try termiflux (and to test it).

use serde_json::{Value, json};

use crate::model::Store;

/// The link of the demo's picture (drawn from `pictures::sample`, not fetched).
pub const PICTURE: &str = "https://example.invalid/sunset.png";

pub fn store() -> Store {
    let mut store = Store::default();
    let user = |id: &str, name: &str| json!({ "id": id, "username": name.to_lowercase(), "global_name": name });
    let me = user("1", "You");
    let (ann, bo, cy) = (user("2", "Ann"), user("3", "Bo"), user("4", "Cy"));
    let channel = |id: &str, kind: u64, name: &str, position: i64, parent: Option<&str>| json!({ "id": id, "type": kind, "name": name, "position": position, "parent_id": parent });
    let ready = json!({
        "user": me,
        "users": [ann, bo, cy],
        "guilds": [
            { "id": "100", "properties": { "name": "Rustaceans" }, "channels": [
                channel("110", 4, "Text channels", 0, None),
                channel("111", 0, "general", 0, Some("110")),
                channel("112", 0, "help", 1, Some("110")),
                channel("120", 4, "Voice", 1, None),
                channel("121", 2, "Hangout", 0, Some("120")),
            ]},
            { "id": "200", "properties": { "name": "Terminal Fans" }, "channels": [
                channel("211", 0, "showcase", 0, None),
            ]},
            { "id": "300", "properties": { "name": "Art Club" }, "channels": [
                channel("311", 0, "drawings", 0, None),
            ]},
        ],
        "private_channels": [
            { "id": "500", "type": 1, "recipients": [ann], "last_message_id": "9000" },
            { "id": "501", "type": 1, "recipients": [bo], "last_message_id": "8000" },
            { "id": "502", "type": 3, "recipients": [ann, bo, cy], "last_message_id": "7000" },
        ],
        "relationships": [{ "id": "3", "type": 1, "nickname": "Bobby", "user": bo }],
        "pinned_dms": ["501"],
        "presences": [
            { "user": { "id": "2" }, "status": "online", "mobile": true },
            { "user": { "id": "3" }, "status": "idle", "custom_status": { "text": "making tea", "emoji_name": "🍵" } },
            { "user": { "id": "4" }, "status": "dnd" },
            { "user": { "id": "1" }, "status": "online", "custom_status": { "text": "trying termiflux" } },
        ],
        "user_settings": { "guild_folders": [
            { "id": 9, "name": "Hobbies", "color": 15277667, "guild_ids": ["200", "300"] },
            { "id": -1, "guild_ids": ["100"] },
        ]},
    });
    store.ready(&ready);
    // Ids hold their time (ms since 2015 << 22, as Discord's): a few minutes apart, today.
    let now_ms = chrono::Utc::now().timestamp_millis() as u64 - 1_420_070_400_000;
    let id = |minutes_ago: u64| (((now_ms - minutes_ago * 60_000) << 22) | 1).to_string();
    let at = |minutes_ago: u64| (chrono::Utc::now() - chrono::Duration::minutes(minutes_ago as i64)).to_rfc3339();
    let msg = |channel: &str, ago: u64, author: &Value, content: &str| json!({ "id": id(ago), "channel_id": channel, "author": author, "content": content, "timestamp": at(ago) });
    let mut photo = msg("500", 3, &ann, "look what I drew");
    photo["attachments"] =
        json!([{ "filename": "sunset.png", "url": PICTURE, "content_type": "image/png", "size": 182_000 }]);
    let mut reply = msg("500", 1, &me, "that's **great**, I love the colours");
    reply["referenced_message"] = json!({ "author": ann, "content": "look what I drew" });
    let histories = [
        (
            "500",
            vec![
                msg("500", 40, &ann, "hey! did you try termiflux yet?"),
                msg("500", 39, &me, "yes, I'm in it *right now*"),
                msg("500", 38, &me, "it has `markdown`, ~~typos~~ and ||spoilers||"),
                photo,
                reply,
            ],
        ),
        ("501", vec![msg("501", 120, &bo, "see you at 6?"), msg("501", 118, &me, "yep 👍")]),
        (
            "502",
            vec![msg("502", 300, &cy, "group plans for the weekend:"), msg("502", 299, &cy, "> hiking\n> pizza after")],
        ),
        (
            "111",
            vec![
                msg("111", 60, &bo, "# Welcome to the server\nRead the rules in <#112>, be nice to <@2>."),
                msg("111", 20, &ann, "```rust\nfn main() {\n    println!(\"hello from a code block\");\n}\n```"),
                msg("111", 5, &cy, "anyone around? <:wave:12345>"),
                {
                    let mut ping = msg("111", 2, &ann, "<@1> you should see this");
                    ping["mentions"] = json!([{ "id": "1" }]);
                    ping
                },
            ],
        ),
    ];
    for (channel, list) in histories {
        let newest_first: Vec<Value> = list.into_iter().rev().collect();
        store.history(channel, &Value::Array(newest_first));
        store.loaded.insert(channel.to_owned());
    }
    // Read up to a point: general has two new messages (one pings you), the group DM one.
    let read = |channel: &str, last: &str, pings: u32| {
        (channel.to_owned(), crate::model::Read { last: last.parse().unwrap_or(0), mentions: pings })
    };
    let general = store.messages["111"].clone();
    let group = store.messages["502"].clone();
    let last_of = |list: &Vec<crate::model::Message>| list.last().map_or(String::new(), |m| m.id.clone());
    let (ann_dm, bo_dm) = (last_of(&store.messages["500"]), last_of(&store.messages["501"]));
    store.read.extend([
        read("500", &ann_dm, 0),
        read("501", &bo_dm, 0),
        read("502", &group[0].id, 1),
        read("111", &general[1].id, 1),
    ]);
    for list in [&general, &group, &store.messages["500"].clone(), &store.messages["501"].clone()] {
        let channel = list[0].channel.clone();
        let last = list.last().and_then(|m| m.id.parse().ok()).unwrap_or(0);
        if let Some(c) = store
            .guilds
            .iter_mut()
            .flat_map(|g| g.channels.iter_mut())
            .chain(store.dms.iter_mut())
            .find(|c| c.id == channel)
        {
            c.last_message = last;
        }
    }
    for channel in ["112", "211", "311"] {
        store.history(channel, &json!([]));
        store.loaded.insert(channel.to_owned());
    }
    store
}
