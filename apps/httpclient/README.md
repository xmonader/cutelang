# httpclient

A desktop program for trying out web interfaces, written in Cute with Qt
Widgets.

## What it does

- Requests with method, address, query parameters, headers, basic or bearer
  authentication and a body: text, JSON, form, multipart with files, or one file.
- Collections are folders of JSON files below `FOLDER/collections`. Keys are
  sorted and a text body is a list of lines, so git shows what changed.
- Environments with variables written `{{name}}`, usable in the address,
  parameters, headers, authentication and bodies. A request with an unknown
  variable is not sent, and the message names all of them.
- Several tabs, sent at the same time, each with cancel and a time limit.
- The response: status, time, size, headers, cookies, redirects, what was sent,
  and the body as formatted and coloured JSON, a tree, text, bytes or a picture,
  with search and save.
- Checks of the status, a header or a JSON path, saved with the request and run
  for a folder (Ctrl+R).
- Import of a curl command (read, never run) and copy as curl. A command with an
  option that is not known is refused: its value could be taken for the address.
- History of what was sent, and the open tabs are back after a restart.

## Build, run, test

In this folder:

    make run                      # builds and starts it
    make run ARGS="/path/folder"  # with the collections of that folder
    make test

Or with CMake alone:

    cmake -S . -B build -G Ninja -DCMAKE_PREFIX_PATH=<cutelang>/cmake
    cmake --build build && ctest --test-dir build

It needs Qt 6.5 or newer with Widgets and Network, and QCoro. The tests talk
only to servers inside the test program on 127.0.0.1.

## Where things are kept

`httpclient [FOLDER]` opens FOLDER as the workspace. Without it the workspace is
`workspace` inside the data folder. The data folder is the usual one for
application data, or `$HTTPCLIENT_DATA`.

| File | Holds |
|------|-------|
| `FOLDER/collections/**.json` | the requests |
| `FOLDER/environments/*.json` | variables; a secret one has no value here |
| `DATA/secrets.json` | the secret values, and the passwords typed into open tabs |
| `DATA/history.json` | the last 200 requests sent |
| `DATA/session.json` | the open tabs |

The files in DATA can be read only by you. They are not encrypted, and that
includes `secrets.json`: every password and token in it is there as plain text.
Anyone who can read your files, or a backup of them, can read it.

## Secrets

Mark a variable as secret in the environment editor. Its value is then shown as
dots, stored only in `secrets.json`, and replaced by `{{name}}` wherever it was
typed in literally before something is saved (collection, history, open tabs).
Saving a request to a collection asks first when it would be rewritten so.
A stored value stays when a fetched version of the environment file no longer
lists its variable. Messages and the "Sent" view hide it. "Copy as curl" asks before it puts values
in.

### Passwords typed into a request

A request can hold a password or token without a variable: in a header such as
`Authorization` or `Cookie`, in the password or token field of Auth, in a query,
form or JSON body field with a telling name (`token`, `password`, `api_key` and
the like), or before the host in the address. Saving such a request to a
collection asks:

- "Keep as a secret" (the default) makes a secret variable in the chosen
  environment, with a free name such as `token` or `token-2`, and puts
  `{{token}}` in the request. With no environment chosen it uses one called
  `secrets`, makes it if needed, and chooses it. The request then works only
  with an environment that has the variable.
- "Save as it is" writes the value into the collection file. The question comes
  again at the next save.
- "Cancel" writes nothing.

The open tabs never put such a value into `session.json`. It goes into
`secrets.json`, `session.json` holds a mark in its place, and the tab comes back
complete at the next start. If the value is gone from `secrets.json`, the field
comes back empty and the program says so. The history leaves these values out.

A value under a name the program does not know (a header `X-Login`, say) is not
recognised: it is written like any other text. Use a secret variable for it.

### Limits

- A value shorter than 4 characters is not searched for in texts, and a short one
  only as a whole word. A whole word can still be part of a host name, so a
  secret such as `test` also matches in `api.test.invalid`.
- A value is found as it is, percent-encoded or escaped as in JSON, not when it
  is encoded otherwise (base64, for example).
- A typed password that is not a variable is part of "Copy as curl".
- What a server sends back is shown and saved as it is, also if it repeats a
  token.
- A collection you got from others can send your variables to any address it
  names. Read a request before sending it with a real token.

## Redirects and certificates

Redirects are followed by the program itself, at most 10. To another server
(another scheme, host or port) only `Accept`, `Accept-Language`, `User-Agent`
and `Content-Type` are sent on, and only if they hold no secret. A request with a
body is not repeated to another server.

A certificate that does not verify ends the request before anything is sent. The
Options tab of a tab can accept it for that tab; this is not saved.

## Limits

- A response body is cut at 100 MB; above 64 MB it is not formatted.
- Files sent in a body: 100 MB. A body after filling in variables: 20 million
  characters.
- A request holds at most 2,000 rows in each table and 200 checks; a request file
  at most 5 MB, an environment file 1 MB. A file with an unknown key or a value
  of the wrong kind is reported and left alone.
- The text view shows the first 8 million lines. JSON whose formatted form would
  be over 150 MB is shown as it came.
- A table cell edited in place keeps at most 32,767 characters. The other fields
  keep long values.
- The tree shows the first 500 values of each object or array.
- Search ignores the case of the letters A to Z only, and marks at most 10,000
  places.
- No cookie jar: cookies are sent only if written as a header.
- No client certificates, proxy settings, OAuth flows, WebSocket or scripting.
- One copy of the program runs per data folder.

## Layout

    src/domain/    requests, variables, redaction, preparing, curl, JSON, checks
    src/net/       one exchange: redirects, limits, time, cancel
    src/storage/   collections, environments, secrets, history, open tabs
    src/ui/        window, request tab, response views, dialogs
    test/          domain, network, storage and window tests

## Measured

Release build, offscreen, one run on a shared machine, server on 127.0.0.1:

| Case | Result |
|------|--------|
| 50 MB of JSON: answer complete, first view, formatted | 0.16 s, 0.18 s, 1.6 s |
| Longest hold of the event loop while doing so | 21 ms |
| Memory (resident) before, after | 52 MB, 281 MB |
| Search in it | 0.14 s, held 5 ms |
| 100 requests at once, each answered after 0.5 s | all in 0.62 s, longest hold 93 ms |
| Start with 2,000 saved requests (window, files cached) | 184 ms |
