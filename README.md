# gmail-rs

**A fast, tiny, native Windows client for Gmail, written in Rust, made to look and work like Gmail itself.**

No Electron, no browser engine, no GPU driver: one `gmail-rs.exe` that opens instantly and uses about **25 MB of RAM**, plus a **3 MB** background helper for notifications.

- 📬 Gmail's layout: opens in **All Mail**, labels with colors, Inbox, Starred, Important, Sent, Drafts, Spam, Trash, search with Gmail's operators. Inbox tabs (Primary, Promotions, Social, Updates), importance markers and the "Inbox" chip are there if you want them (Settings), off by default
- 👥 **Several accounts at once**: switch with one click on their avatars in the top bar (each shows its unread count) or with **Ctrl+1…9**, or read them together in **All inboxes**, one list with each account's picture on its mail (search there looks in every account)
- 🔔 **Notifications for every signed-in account**, even when the window is closed, with **Archive** and **Mark as read** buttons (and **Copy code** when the mail has a sign-in code). Clicking one opens that message in the right account. Over 60 notification sounds, and each account can have its own
- ✉️ Real HTML mail: tables, images, buttons, links, quoted text folded behind "•••", dark mode that keeps newsletters readable
- 🎨 16 color themes (Ocean, Forest, Sunset, Grape, Sepia, pure Black for OLED…), each in light and dark, following Windows or set by hand, and zoom for a bigger or smaller look
- ✍️ Compose, reply, reply all and forward, with bold, italic, links and lists, attachments (drag files in, or paste a screenshot), Cc/Bcc, address suggestions, **spell check** (English and Hebrew, right-click for suggestions), autosaved drafts and **Undo send**. It asks before sending without a subject or a file you wrote about, and nothing is lost if you close the window right after typing or while offline
- ↩️ Undo for archive, delete, spam, label changes and discarded drafts
- 🧹 Gmail's little helpers: **Unsubscribe** next to the sender (one click where the sender supports it), a **Copy code** button on verification mails, a sender card with their other mail, **Download all** attachments, and right-click on links to copy them
- 🔎 Search suggests your recent searches and people as you type, and the results have quick filters (time, unread, attachment, starred)
- 🗂️ Drag conversations onto a label, Inbox, Spam or Trash; right-click a label to change its color, rename it, hide it or add a sublabel
- ↔️ Real right-to-left support for Hebrew and Arabic, including mixed Hebrew/English lines, in the list, messages, menus and while typing
- ✨ Smooth motion: popups and dialogs spring in and out, buttons dip when pressed, pages slide and fade (follows Windows' "Animation effects" setting)
- ⌨️ The Gmail keyboard shortcuts you already know (c, r, a, f, e, #, s, u, j/k, n/p, ; and :, /, g then i, ? for the list), plus the arrow keys, Shift+click to select a range, Ctrl+N, Ctrl+Z and the mouse's back and forward buttons
- 🔒 Your mail goes only between your PC and Google, through your own OAuth client

`gmail-rs.exe --demo` shows made-up mail for three fake accounts (one in Hebrew) and needs no Google account.

## Setup (one time)

Google requires every desktop app to have its own OAuth client. It's free:

1. Open [Google Cloud Console](https://console.cloud.google.com/) and create a project (or reuse the one from calendar-rs).
2. **APIs & Services → Library**: enable the **Gmail API**.
3. **OAuth consent screen**: choose External and add every Gmail address you want to use as a test user.
   *Apps left in "Testing" get refresh tokens that expire after 7 days; the app then asks you to sign in again. Publishing the app avoids that. Google doesn't need to verify an app that only you use; you'll just see an "unverified app" warning when signing in.*
4. **Credentials → Create credentials → OAuth client ID → Desktop app → Download JSON**.
5. Put the downloaded `client_secret_….json` in `%APPDATA%\gmail-rs\`. (If calendar-rs is already set up, gmail-rs uses its client automatically.)

Then click **Sign in with Google**, and **Add another account** in the avatar menu for each other account.

You can also set `GMAIL_CLIENT_ID` and `GMAIL_CLIENT_SECRET` as environment variables.

## Notifications

Turning notifications on (Settings → Notifications, on by default) starts `gmail-rs.exe --background`, a tray helper that checks every account every 5 seconds (every 30 while you are away from the PC) and starts with Windows. Per account you can choose all new mail, Primary only (default), important only, or none.

Sounds: Windows' own notification sounds, 22 small sounds built into gmail-rs (chime, marimba, bubble, coin…), the .wav files that come with Windows, or any .wav of your own. Pick a default and give any account its own sound, so you can tell which inbox got mail without looking.

## Where things are

| | |
|---|---|
| Settings, accounts list | `%APPDATA%\gmail-rs\settings.json` |
| Sign-in tokens | Windows Credential Manager, `gmail-rs` |
| Messages not yet saved or sent | `%APPDATA%\gmail-rs\unsaved` (removed once Gmail has them) |
| Cached labels, first All Mail page, images | `%LOCALAPPDATA%\gmail-rs\cache` |

## Build

Needs Rust (the repo pins the MSVC toolchain) and Visual Studio's C++ build tools.

```powershell
./build.ps1          # target\release\gmail-rs.exe
```

The background helper locks the exe; quit it from its tray icon (or stop `gmail-rs.exe --background`) before rebuilding.

## License and disclaimer

MIT licensed, see [LICENSE](LICENSE).

gmail-rs is an independent, unofficial project. It is not made, endorsed or supported by
Google LLC. Google and Gmail are trademarks of Google LLC and are used here only to describe
what the app works with. The app uses Google's public APIs; using them is subject to the
[Google APIs Terms of Service](https://developers.google.com/terms) and the
[Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy)
for the OAuth client you create. The icon and all code are original.
