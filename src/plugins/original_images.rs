// SPDX-License-Identifier: GPL-3.0-only
// Fishcord contributors 2026. Portions derived from Ashcord (Copyright (c) 2026 Tjabooo, MIT); see THIRD_PARTY_LICENSES.md.

//! Load images and attachments at their original quality (Vencord: FixImagesQuality).
//!
//! Discord hands clients resized, re-encoded `media.discordapp.net` proxy links next to the original
//! CDN URL. Phoenix renders the proxy link; Fishcord swaps `proxy_url` back to `url` for attachments
//! and embed media, in live gateway events and in REST history.

use super::{Cx, Dispatch, Info, Plugin, Request, Response, walk_val};
use crate::val::Val;

pub struct OriginalImages;

const DISCORD_MEDIA_HOSTS: &[&str] = &[
    "https://cdn.discordapp.com/",
    "https://media.discordapp.net/",
    "https://images-ext-1.discordapp.net/",
    "https://images-ext-2.discordapp.net/",
];

pub fn is_discord_media(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    DISCORD_MEDIA_HOSTS.iter().any(|h| lower.starts_with(h))
}

/// Walk a JSON tree and point every Discord `proxy_url` at its original `url`. Returns true if
/// anything changed.
pub fn restore_original_urls(root: &mut Val) -> bool {
    let mut changed = false;
    walk_val(root, &mut |v| {
        let Val::Map(_) = v else { return };
        let url = v.str_at(&["url"]).map(str::to_string);
        let proxy = v.str_at(&["proxy_url"]).map(str::to_string);
        let (Some(url), Some(proxy)) = (url, proxy) else {
            return;
        };
        if url != proxy && is_discord_media(&url) {
            v.set("proxy_url", Val::Str(url));
            changed = true;
        }
    });
    changed
}

impl Plugin for OriginalImages {
    fn info(&self) -> Info {
        Info {
            id: "original_images",
            name: "Original Images",
            vencord: "FixImagesQuality",
            about: "Load attachments and embed media at their original quality instead of resized proxies.",
            tags: &["media", "performance"],
        }
    }
    fn uses_gateway(&self) -> bool {
        true
    }
    fn wants_response(&self, method: &str, _route: &str) -> bool {
        method == "GET"
    }
    fn on_response(&self, cx: &mut Cx, _req: &Request, res: &mut Response) {
        if cx.cfg.plugins.original_images.rewrite_rest && restore_original_urls(&mut res.body) {
            res.changed = true;
        }
    }
    fn on_dispatch(&self, cx: &mut Cx, d: &mut Dispatch) {
        if !cx.cfg.plugins.original_images.rewrite_gateway {
            return;
        }
        let Some(event) = d.event().map(str::to_string) else {
            return;
        };
        if !event.starts_with("MESSAGE_") {
            return;
        }
        if let Some(data) = d.data()
            && restore_original_urls(data)
        {
            d.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::testing::{World, j};

    #[test]
    fn rewrites_attachment_and_embed_urls() {
        let mut msg = j(r#"{
            "attachments":[{"url":"https://cdn.discordapp.com/attachments/1/2/pic.png","proxy_url":"https://media.discordapp.net/attachments/1/2/pic.png?width=400&height=300"}],
            "embeds":[{"image":{"url":"https://cdn.discordapp.com/attachments/1/2/embed.png","proxy_url":"https://media.discordapp.net/attachments/1/2/embed.png?width=80"}},
                      {"url":"https://example.com/page","proxy_url":"https://images-ext-1.discordapp.net/external/abc/https/example.com/page"}]
        }"#);
        assert!(restore_original_urls(&mut msg));
        let att = &msg.at(&["attachments"]).unwrap().as_list()[0];
        assert_eq!(
            att.str_at(&["proxy_url"]),
            Some("https://cdn.discordapp.com/attachments/1/2/pic.png")
        );
        let img = &msg.at(&["embeds"]).unwrap().as_list()[0];
        assert_eq!(
            img.str_at(&["image", "proxy_url"]),
            Some("https://cdn.discordapp.com/attachments/1/2/embed.png")
        );
        // A non-Discord URL with a Discord proxy stays proxied.
        let page = &msg.at(&["embeds"]).unwrap().as_list()[1];
        assert!(
            page.str_at(&["proxy_url"])
                .unwrap()
                .starts_with("https://images-ext-1.")
        );
        assert!(!restore_original_urls(&mut msg), "second pass is a no-op");
    }

    #[test]
    fn gateway_and_rest() {
        let mut w = World::new();
        w.cfg.plugins.original_images.enabled = true;
        let d = w.dispatch(
            &OriginalImages,
            r#"{"op":0,"t":"MESSAGE_CREATE","d":{"id":"5","attachments":[{"url":"https://cdn.discordapp.com/attachments/1/2/a.png","proxy_url":"https://media.discordapp.net/attachments/1/2/a.png?width=1"}]}}"#,
        );
        assert!(d.changed);
        let att = &d.payload.at(&["d", "attachments"]).unwrap().as_list()[0];
        assert_eq!(
            att.str_at(&["proxy_url"]),
            Some("https://cdn.discordapp.com/attachments/1/2/a.png")
        );

        let res = w.response(
            &OriginalImages,
            "GET",
            "/channels/9/messages",
            r#"[{"id":"5","attachments":[{"url":"https://cdn.discordapp.com/attachments/1/2/a.png","proxy_url":"https://media.discordapp.net/attachments/1/2/a.png?width=1"}]}]"#,
        );
        assert!(res.changed);
        let first = &res.body.as_list()[0];
        let att = &first.at(&["attachments"]).unwrap().as_list()[0];
        assert_eq!(
            att.str_at(&["proxy_url"]),
            Some("https://cdn.discordapp.com/attachments/1/2/a.png")
        );
    }
}
