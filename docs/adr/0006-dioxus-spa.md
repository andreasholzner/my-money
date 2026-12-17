# Dioxus single-page app over a JSON API

The UI is a Dioxus single-page app compiled to WebAssembly, talking to the Rust backend through a JSON API, the same shape as the owner's trip-archive. One responsive web app serves desktop and phone and can be installed on the phone's home screen; everything must be possible on the phone, with less comfort accepted. Code is mostly Rust ([ADR-0001](0001-rust-for-own-tooling.md)); JavaScript or TypeScript is allowed as glue for interactive widgets such as charts. Dioxus was preferred over Leptos because it could also build a native app from the same code, which is not planned.

## Considered Options

- Server-rendered HTML from Rust with small vendored JavaScript libraries: rejected, the owner wants a rich UI.
- A native phone app: rejected, the web app is enough.
