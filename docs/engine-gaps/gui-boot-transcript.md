# Transcript: the real Webfold GUI in the webfold engine

Recorded 2026-11-30 on the workstation, debug build of this branch, against the SPA of `webfold-webgui` main `f669b35f`
(`nix build .#webgui-spa`, 25 MB), served on a spare loopback port by `examples/spa_static.rs`. Not the owner's dev stack.

    spa_static <spa dir> 18391                      # static files under /app, SPA fallback
    WEBFOLD_ALLOW_LOOPBACK=1 WEBFOLD_JS_BUDGET_MS=600000 \
      webfold headless serve 18392 --js-trace=throw
    gui_boot_probe ws://127.0.0.1:18392/ http://127.0.0.1:18391/app 5000 shot.b64 \
      "" "document.title" "document.body.innerText.length" ...

(`WEBFOLD_JS_BUDGET_MS=600000`: the debug build needs about 60 s for this page, the default budget is 30 s.)

## Home page (`evidence/gui-boot-home.txt`, screenshot `evidence/gui-home.png`)

    title:                      "Webfold"
    body.innerText.length:      953
    all elements:               552 (13 buttons, 28 links)
    exceptions / console errors: none (one caught, expected `SyntaxError` from `JSON.parse(undefined)` in the page's own try/catch)
    requests: the shell, theme-boot.js, ~60 chunks and CSS under /_app, GET /api/gui/session (404 from the static server),
              two POSTs to the app's analytics host (see "Notes")
    text: "Webfold Toggle Sidebar | New chat | Chat | Projects NEW | Goals NEW | Library | Sources NEW | ... | Webfold |
           Web extraction and search | Search | Ask | Get verified answers with exact quote provenance ... | Account Usage |
           Service unavailable | The account service could not be reached."

## A click (`evidence/gui-click-sources.txt`)

    953 chars before the click
    button "Sources NEW".click()
    1157 chars after the click
    Sources view is showing   ("Sources | This route is planned in the OpenPencil design ...")

The app is mounted, routes on the client and runs event handlers.

## Notes

- The screenshot (`Page.captureScreenshot`) is the engine's own rendering: text and structure are right, **no CSS is applied**
  (linked stylesheets are not applied to layout, see PROGRESS.md).
- "Service unavailable" is the app's correct reaction to `/api/gui/session` answering 404: the static server has no API.
- The app's analytics (`POST https://posthog.tas.twn.network/i/v0/e/`, twice) went out from the engine. A QA run that must stay
  offline needs a network policy that refuses non-loopback hosts.
- The 60 s is the debug build's interpreter speed; a release build was not measured.
