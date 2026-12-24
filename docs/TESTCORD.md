# Testcord plugins in Fishcord

[Testcord](https://github.com/TestcordDev/Testcord) bundles Vencord's, Equicord's and its own plugins: 911 at commit `1504442` (17 December 2026). Fishcord does the job of 58 of them with 40 plugins of its own.

They are rewrites, not copies. Testcord's plugins are JavaScript that patches Discord's web client while it runs. Phoenix is a native program with nothing of that kind to patch, so a plugin can only come along if its job can be done to the traffic between Discord and its servers.

## Covered

| Testcord plugin | From | Fishcord plugin |
| --- | --- | --- |
| Abbreviation | Testcord | `text_replace` |
| Annoiler | Testcord | `text_style` |
| AnonymiseFileNames | Vencord | `anonymise_files` |
| AntiPing | Testcord | `anti_ping` |
| AntiRickroll | Testcord | `rickroll_warning` |
| AutoDNDWhilePlaying | Vencord | `auto_dnd` |
| BlockKeywords | Equicord | `block_keywords` |
| BoldText | Testcord | `text_style` |
| ClapText | Testcord | `text_style` |
| CleanChannelName | Equicord | `clean_channel_names` |
| ClearURLs | Vencord | `clear_urls` |
| ClientSideBadges | Testcord | `fake_badges` |
| ClientSideBlock | Equicord | `hide_users` |
| ContentWarning | Equicord | `content_warning` |
| CustomRPC | Vencord | `custom_rpc` |
| Declutter | Equicord | `declutter` |
| EmbeddedURLs | Testcord | `embeddable_links` |
| FakeNitro | Vencord | `fake_nitro` |
| FixImagesQuality | Vencord | `original_images` |
| GameActivityToggle | Vencord | `game_activity_toggle` |
| GhostPingAlert | Testcord | `ghost_ping` |
| Grammar | Testcord | `polish_wording` |
| IgnoreActivities | Vencord | `presence_tweaks` |
| IgnoreCalls | Equicord | `ignore_calls` |
| ILoveSpam | Vencord | `show_spam` |
| JunkCleanup | Testcord | `declutter` |
| KeywordNotify | Equicord | `keyword_notify` |
| LeetText | Testcord | `text_style` |
| MessageLogger | Vencord | `message_logger` |
| NoBlockedMessages | Vencord | `no_blocked_messages` |
| NoEditedTimestamp | Testcord | `hide_edited` |
| NoProfileThemes | Vencord | `declutter` |
| NormalizeMessageLinks | Equicord | `normalize_links` |
| NoTrack | Vencord | `no_track` |
| Nyaaa | Testcord | `text_style` |
| PolishWording | Equicord | `polish_wording` |
| ProfanityFilter | Testcord | `text_replace` |
| Questify | Equicord | `no_quests` |
| RelationshipNotifier | Vencord | `relationship_notifier` |
| RevealAllSpoilers | Vencord | `reveal_spoilers` |
| SentFromMyUname | Testcord | `signature` |
| Signature | Equicord | `signature` |
| SilenceUsers | Equicord | `anti_ping` |
| SilentMessageToggle | Vencord | `silent_messages` |
| SilentMessageToggle | Vencord | `silent_mentions` |
| SilentTyping | Vencord | `silent_typing` |
| SmallCaps | Testcord | `text_style` |
| SpaceOut | Testcord | `text_style` |
| SpotifyActivityToggle | Equicord | `presence_tweaks` |
| StickerBlocker | Equicord | `sticker_blocker` |
| TalkInReverse | Equicord | `text_style` |
| TextReplace | Vencord | `text_replace` |
| TriggerWarning | Testcord | `content_warning` |
| TypingTweaks | Vencord | `hide_typing` |
| Unindent | Vencord | `unindent` |
| VaporwaveText | Testcord | `text_style` |
| WriteUpperCase | Equicord | `polish_wording` |
| ZeroWidthSanitizer | Testcord | `strip_invisible` |

Differences worth knowing:

- **Buttons and menus** don't exist here. Where the original adds a chat bar button (SilentMessageToggle, BoldText), the Fishcord plugin applies to every message while it is on.
- **Hidden messages** leave a short grey note. Removing them from history would make Discord think it had reached the start of the channel.
- **Text styles** are one plugin, `text_style`, with a style to choose.

## Can't be ported

- **Interface changes:** themes, layouts, icons, extra buttons, context menus, tooltips, tabs, previews, animations. This is most of the list.
- **Voice and video:** audio processing, stream quality, soundboards, noise suppression. That traffic is encrypted end to end and never passes through Fishcord.
- **Client behaviour:** keybinds, drafts, notification sounds, slash commands, the crash handler, performance patches.
- **Browser and Electron tools:** developer tools, custom CSS and JavaScript, window handling.

## Left out on purpose

Some Testcord plugins could work here but only exist to be used against other people, or put your own account at risk:

- Mass messages and spam: MassDM, DMBomb, FloodPanel, AutoBump, everytwo and similar.
- Token tools: TokenImporter, DXTokenImporter, LoginWithToken, ApiSniper.
- Gift and account snipers, self-bots and remote control.
- Tracking people: Stalker, Surveillance, the OSINT toolkit.
- Dodging moderation or other people's logs: AntiFilter, SafeNumbers, SilentEdit, AntilogPremium.
- Impersonation and fake system messages.

## Adding one

If a plugin you miss acts on messages, events, your status or profiles, it can probably be written in a few lines: see [PLUGINS.md](PLUGINS.md#writing-a-plugin).
