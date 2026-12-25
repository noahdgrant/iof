# The project website

The website is at <https://noahdgrant.github.io/iof/>, built by [Zola](https://www.getzola.org/) and deployed by [`.github/workflows/site.yml`](../.github/workflows/site.yml) on each push to `main`. Zola is one program with no Node build, it has drafts and a blog built in, and it refuses a broken link between pages. `scripts/build-site.sh` pins its version.

No page is a copy. `scripts/build-site.py` makes the home page from the [README](../README.md) and the guides from the `.md` files directly in [`docs/`](../docs), except the coding standards, so change the README and those files. A link in them to a file the site has no page for goes to that file on GitHub.

## Look at it on your machine

It needs Python 3.11 or later, and the network the first time, to download the pinned tools. From the repository's root:

```sh
scripts/build-site.sh --drafts --base-url http://127.0.0.1:8000
python3 -m http.server --bind 127.0.0.1 --directory site/public 8000
```

Then open <http://127.0.0.1:8000>.

## Write a post

Add a Markdown file to `site/blog/`; its name is its address. Start it with:

```toml
+++
title = "The title"
date = 2026-01-31
description = "One sentence, shown in the list of posts and in link previews."
draft = true
+++
```

While it says `draft = true`, the built site has no trace of it. Read it with `--drafts` as above. **To publish it, remove the `draft` line** and set the date, in a change request. The repository is public, so a draft can be read on GitHub.

Link other documents of the repository by their relative path, such as `../../docs/quickstart.md`. The build refuses a post that links a version of a design whose Status is not Approved.

## Turn on GitHub Pages

Once, in the repository's settings, under Pages, set the source to **GitHub Actions**. Until then the deploy job on `main` fails.
