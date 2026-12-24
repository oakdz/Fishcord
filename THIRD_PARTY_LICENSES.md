# Third-party notices

Fishcord as a whole is licensed under the GNU General Public License, version 3 (GPL-3.0-only).
See `LICENSE`.

## Ashcord

The network proxy architecture, gateway value/codec layer, CA/trust tooling and the original seven
plugin implementations were ported from Ashcord:

- Project: https://github.com/Tjabooo/ashcord
- Copyright (c) 2026 Tjabooo
- License: MIT (reproduced below)

Those portions remain available from their original author under the MIT License, and are included
in Fishcord under GPL-3.0-only. Fishcord's additions (the additional plugins, mutable response and
reply plugin API, own access gate, in-client Fishcord settings page, local control API, launcher and
CLI) were written for Fishcord.

```
MIT License

Copyright (c) 2026 Tjabooo

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Testcord, Equicord and Vencord

Several plugins do the same job as plugins from these projects, which Testcord bundles. They were rewritten in Rust for a
different place (network traffic instead of Discord's web client). `polish_wording`, `clean_channel_names`,
`strip_invisible`, `embeddable_links` and `rickroll_warning` also take word lists, character ranges, name-cleaning rules
or default hosts from the originals.

- Testcord: https://github.com/TestcordDev/Testcord
- Equicord: https://github.com/Equicord/Equicord
- Vencord: https://github.com/Vendicated/Vencord, Copyright (c) Vendicated and contributors
- License: GPL-3.0-or-later, included here under GPL-3.0

## Other Rust dependencies

The crate dependencies listed in `Cargo.lock` are used under their respective licenses; run
`cargo install cargo-license && cargo license` for the full list.
