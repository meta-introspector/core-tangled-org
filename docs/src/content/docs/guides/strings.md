---
title: Strings
description:
  Share single-file text snippets stored in your own account, with a
  page, a raw URL, and stars.
---

A string is a single text file you publish from your account, like a
gist. It is stored with your account by your account provider; no knot
is involved.

```sh
$ curl https://tangled.org/strings/alice.tngl.sh/3lzx7k2abcd2s/raw
#!/bin/sh
echo hello
```

## Creating a string

Open `/strings/new`, enter a file name, an optional description, and the
contents, then save.

| Field       | Limit                             |
| ----------- | --------------------------------- |
| File name   | 140 characters                    |
| Description | 256 characters                    |
| Contents    | Plain text, up to 1,000,000 bytes |

The page highlights the contents based on the file name.

## Viewing and sharing

Each string has a page at `/strings/<handle>/<id>` and appears on your
profile. Others can star it and leave comments. Strings are always
public: anyone can read them.

Append `/raw` to get the contents as `text/plain` with the original file
name in the `Content-Disposition` header. Responses are cached for 60
seconds, so an edit can take up to a minute to show at the raw URL.

## Editing and deleting

On your own string, select **Edit** to change the name, description, or
contents. **Delete** removes it from your account; it can take a few
seconds for the string page and raw URL to stop working.
