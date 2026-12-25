# Privacy policy for gmail-rs

*Last changed: December 25, 2026*

gmail-rs is a mail program that runs on your own Windows PC. There is no gmail-rs server: nobody but you and Google gets your data, and the author of the program never sees any of it. The same goes for [calendar-rs](https://github.com/Daniel-Geron/calendar-rs#privacy), which can use the same Google sign-in client for your calendars, your tasks and the files you attach to events.

## What it uses, and what for

You sign in on Google's own page and decide what gmail-rs may use:

- **Your Gmail**: messages, attachments, drafts, labels, filters and mail settings, to show them to you and to do what you ask for (write, send, sort, search, delete)
- **Your calendar's events**: to show invitations and send your answer
- **Your name, email address and profile picture**: to show which account is which

## What is kept, and where

Everything is on your PC only:

- the Google sign-in, in the Windows Credential Manager
- your settings, templates, and what you snoozed, scheduled, muted or blocked, in `%APPDATA%\gmail-rs`
- messages you haven't finished or sent yet, in `%APPDATA%\gmail-rs\unsaved`, until Gmail has them
- the first page of your mail, labels and pictures, in `%LOCALAPPDATA%\gmail-rs\cache`, so that it opens quickly

## Who it talks to

- **Google**, over an encrypted connection, for everything above
- **The addresses in your mail**, when a message has pictures on the internet (like any mail program; you can turn this off in Settings), when you click a link, or when you click Unsubscribe

There are no ads, no analytics and no tracking. Your data isn't sold, isn't given to anybody else and isn't used to train AI models.

gmail-rs's use and transfer of information received from Google APIs adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

## Deleting your data

**Sign out** in gmail-rs cancels its access at Google and removes the sign-in and the stored mail of that account from your PC. Messages you hadn't sent yet stay in the `unsaved` folder until you sign in again or delete them. Deleting the two `gmail-rs` folders above removes everything else.

You can also remove its access at any time in your [Google Account](https://myaccount.google.com/connections).

## Questions

Please [open an issue](https://github.com/Daniel-Geron/gmail-rs/issues).
