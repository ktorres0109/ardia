# Ardia roadmap

The one checklist for Ardia: everything asked for, planned or recommended.

**Rule for every session and every model:** read this file first, check it against `git log`, continue from the first
open item, and before finishing tick what was done, add anything newly asked for or suggested, and update "Handoff".
`[x]` = built. `[~]` = built, not yet checked in the installed app. `[ ]` = open. `[-]` = decided against.

Standing decisions: new features are built into the app (never as extensions), no sound during testing, changes stay
small, no backups made by scripts, nothing personal goes in this repo.

## Now
- [~] Right-click a pinned tab or Top App > Open in New Tab
- [~] Command-click a Top App opens it in a new tab (replaces upstream's pop out)
- [x] Public GitHub repo, renamed to Ardia, with no personal data (Docs Look stays in)
- [x] DMG download for other people (Apple Silicon, not notarized); 0.2.0 is the first one named Ardia

## Check in the installed app
- [ ] Sign-ins and ad blocking after the Chromium 159 merge
- [ ] Dock shows Ardia's icon
- [ ] Command-Y sidebar library, Esc closes it; swiping skips hidden spaces
- [ ] Command-S hides the sidebar in Google Docs; repeat download says "You already have ..."
- [x] Back, forward and reload buttons in the sidebar
- [ ] Make App: sheet, Dock icon, running dot, quit, remove, right-click items
- [ ] Sign-in codes from Messages (needs Full Disk Access)
- [ ] Keep This Site Awake and Your Own Style rows
- [ ] Keep in This Space; Save for Later and Close
- [ ] Docs Look, Video Enhance presets and Sound EQ on real sites
- [ ] PowerPoint viewer on a real deck

## Built
- [x] Option + drag gestures open the real New Tab, and Peek works in both engines
- [x] An address typed over a WebKit site goes back to the usual engine
- [x] Read Selection Aloud starts over when new text is picked
- [x] Dark Wikipedia: music pictures, logo and sidebar bars are readable
- [x] A hovered link's address goes away when the next page opens
- [x] Back and forward buttons; find bar arrows to match
- [x] Library (Save for Later), highlights, Copy MLA citation
- [x] Zen-style sidebar library and page icon rail
- [x] Video Enhance with presets, Stats Overlay, Sound EQ
- [x] Pomodoro timer with scroll to change length
- [x] Screen Time, New Tab cards and native command bar
- [x] Page Theme, Docs Look, Reader, Listen, Markdown copy and save
- [x] Privacy: security levels, URL cleaning, fingerprint noise, Allow Once, HTTPS-Only warning, Privacy Report
- [x] Forget When Closed, Allow Copy & Paste, Keep This Site Awake, Your Own Style
- [x] Make App (websites as Mac apps with their iOS icons)
- [x] Peek with Shift + right-click, box select, drag without opening, pinch tab overview
- [x] Word, spreadsheet and PowerPoint viewers
- [x] Web panels, full page screenshot, mouse gestures
- [x] Sign-in codes from Messages, repeat download notice
- [x] Hidden spaces, sites that always open in one space
- [x] Update to Ardia v0.2.52-nightly.4

## Known limits of the public copy
- [ ] New Tab weather uses a placeholder location; hand-made site styles are not included
- [ ] Listen needs a local voice server that is not included

## Recommended next (from a ChatGPT review on 2026-12-17, checked roughly against the code; ask before building)
Security, most important first:
- [ ] Update check or auto update for the DMG: today downloaders never get Chromium security fixes
- [ ] Developer ID signing, hardened runtime, notarization (paid Apple account)
- [ ] Phishing and malware protection in Chromium tabs (Safe Browsing lookups are off in this engine)
- [ ] Warnings for risky downloads
- [ ] Audit: sandbox and site isolation, page-to-app command paths, made apps' isolation
- [ ] Permissions that expire when a site is unused
- [ ] One security check page (engine version, extensions, permissions, protection settings)

General, to verify before building (some may already exist from Ardia):
- [ ] Print and PDF annotation, VoiceOver pass, custom shortcuts, sync, import from other browsers

## Open ideas (ask before building)
- [ ] Playback speed control in the floating video
- [ ] Skip Ad button in the floating video
- [ ] New Tab wallpaper
- [ ] Remember the last download folder
- [x] Archive tabs unused for some hours into the Library
- [ ] Site blocking during a Pomodoro; "Start break" button when it ends
- [ ] Focus mode
- [ ] CPU per tab in the hover card
- [x] One extension install and setup for every space
- [ ] Open .docx files downloaded from web links
- [ ] Charts and SmartArt in the PowerPoint viewer
- [ ] Press Command-W twice to confirm the close warning (needs an engine change)
- [ ] Load more page scripts without a rebuild
- [ ] Remove the unused old PDF dark mode code
- [ ] Own bundle id and data folder, so Ardia can sit beside Ardia on other Macs
- [ ] Developer ID signing and notarization for the DMG (needs a paid Apple account)
- [-] Lock Space
- [-] Snooze tab

## Asked 2026-12-23
- [x] Peek on Shift+click, automatic Peek kept on
- [~] Boosts, like Arc, with the same drop-down
- [x] Update to the newest upstream release (v0.2.53-nightly.10)
- [x] Live calendar preview when hovering a pinned calendar (built in upstream; needs Calendar connected)
- [x] Meetings in Picture in Picture (`mine_call_pip.rs`; checked in a real Jitsi call; Zoom refuses automated joins, so that one is untried)
- [ ] Open extensions in split view from the command bar (confirm the meaning)
- [~] In-browser Spotlight: our features are commands now; tabs, history, bookmarks, site search and math were already there
- [x] Auto-archive after 12 hours (Ardia setting, already on)
- [x] Short search keywords (gg, yt and more already set)
- [x] Ardia name and icon restored
- [ ] UI states for our features: loading, empty, error, overflow, loaded

## Asked 2026-12-28

- [x] Review and test the whole 2026-12-28 list in the real window, fix what turned up (Gmail card stuck on Loading and six review findings)
- [x] Websites follow the clock in WebKit tabs too (Genius, Musescore, Xbox)
- [x] Pull to refresh in WebKit tabs, and a pull waits until the fingers lift
- [x] Turning Forget This Site off keeps the site's data
- [x] Tools say what they did, show what is on, and each has its own icon
- [ ] See websites switch at 10:00 and 19:00
- [ ] Strip debug info again: `rust-objcopy` fails, libLLVM.dylib is missing from the Rust toolchain
- [x] Ctrl+Tab cycles by most recently used (Ardia setting)
- [x] Loading bar at the top of the page, under the bookmarks bar, not in the address bar
- [~] 120 fps for every animation; scrolling as easy as Safari (suggestion button, Video and Sound panels, pull spinner animate)
- [x] Wand button for Look only; Tools section in the Library; no Media section
- [~] Swipe up on the sidebar opens the Library, swipe down closes it (installed; not yet tried on the trackpad)
- [~] Read Aloud easy to find when right-clicking selected text (under Copy in Chromium tabs; not heard yet; missing in WebKit tabs)
- [~] Smart suggestions: video tools, sound controls or Reader when the page fits (installed; Reader seen, video and sound not tried)
- [~] Websites light by day and dark by night (installed; day side seen, the 19:00 switch not yet)
- [~] Themes like Zen: Theme… on the empty sidebar menu (installed)
- [~] Swipe down to refresh: less pull, round spinner (installed; not yet tried on the trackpad)
- [ ] Theme editor from the sidebar's right-click menu
- [~] Live previews for pinned Gmail, Notion and Figma; no permanent red "Now" (Calendar and Gmail installed; Notion and Figma still open)
- [ ] Smooth animations everywhere

## Handoff
Next session: `NEXT-STEPS.md` (not published).
The Mac app is Rust (`crates/`). Tests: `scripts/mine/test.sh -p <crate> --lib <filter>`. Build:
`scripts/mine/sync.sh quick`. Public copy: `scripts/mine/publish.sh`.
