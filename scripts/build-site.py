#!/usr/bin/env python3
"""Lays out what Zola builds the website from, from the repository's own Markdown, so no
page is a copy: the home page is the README's introduction and the sections named in
HOME_SECTIONS, the guides are docs/*.md but NOT_GUIDES, and the posts are site/blog/*.md.

Usage: build-site.py <repository> <empty directory> [--base-url URL] [--drafts]

A relative link to another published document goes to its page, a picture is copied into
the site, and a link to any other file goes to it on GitHub. A post marked as a draft is
checked like any other and then left out, unless --drafts is given. Prints the base URL
the site is built for. Exits 1, saying why, on a link that does not resolve, a link to a
draft, a post's link to a decision of a design that is not Accepted, front matter it does not
know, or a README without the home page's sections.
"""
import argparse
import datetime
import json
import os
import pathlib
import re
import shutil
import sys
import tomllib

HOME_SECTIONS = ('Try it', 'How the parts fit together', 'Where to start')
# In docs, and for working on IoF.
NOT_GUIDES = ('CODING_STANDARDS.md',)
PICTURES = ('.gif', '.jpg', '.png', '.svg')
ASSETS = ('favicon.ico', 'logo-dark.svg', 'logo-light.svg', 'social-preview.png')
FRONT_MATTER = {'title': str, 'date': datetime.date, 'draft': bool, 'description': str}
KINDS = {str: 'text', datetime.date: 'a date, such as 2026-01-31', bool: 'true or false'}
# A fenced block or an inline code span, where a link is only text.
CODE = re.compile(r'(^[ \t]*(`{3,}|~{3,}).*?^[ \t]*\2[`~]*[ \t]*$|(?<!`)(`+)(?!`)(?:(?!\n\n).)+?(?<!`)\3(?!`))', re.M | re.S)
LINK = re.compile(r'\]\(([^)\s]+)\)')
DECISION = re.compile(r'(design|requirements)/[^/]+/decisions/[^/]+\.md')
ACCEPTED = re.compile(r'^\| Status \| Accepted \|$', re.M)


class Refused(Exception):
    pass


class Site:
    def __init__(self, root, stage, base_url, repository, drafts):
        self.root, self.stage, self.base_url, self.repository = root, stage, base_url, repository
        self.drafts = drafts
        self.pages = {'README.md': '_index.md'}
        self.hidden = set()

    def target(self, source, link, publish):
        """Where a relative link of the document `source` goes in the site."""
        if re.match(r'^([a-z][a-z0-9+.-]*:|#)', link, re.I):
            return link
        if link.startswith('/'):
            raise Refused(f'{source}: link to {link} starts at the root; link the file by a relative path')
        path, mark, fragment = link.partition('#')
        linked = pathlib.PurePosixPath(os.path.normpath(os.path.join(os.path.dirname(source), path)))
        if linked.parts[:1] == ('..',):
            raise Refused(f'{source}: link to {link} leaves the repository')
        file = self.root / linked
        if not file.exists():
            raise Refused(f'{source}: link to {link} does not resolve')
        name = str(linked)
        # A post states what IoF does, so it takes that from no decision still open to change.
        if source.startswith('site/blog/') and DECISION.fullmatch(name) and not ACCEPTED.search(file.read_text()):
            raise Refused(f'{source}: links {name}, which is not Accepted')
        if name in self.hidden and publish:
            raise Refused(f'{source}: links the draft {name}, which is not published')
        if name in self.pages:
            return f'@/{self.pages[name]}{mark}{fragment}'
        if linked.suffix in PICTURES:
            if publish:
                copy = self.stage / 'static' / 'files' / linked
                copy.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(file, copy)
            return f'{self.base_url}/files/{name}'
        kind = 'tree' if file.is_dir() else 'blob'
        return f'{self.repository}/{kind}/main/{name}{mark}{fragment}'

    def rewrite(self, source, markdown, publish=True):
        def links(text):
            return LINK.sub(lambda m: f']({self.target(source, m[1], publish)})', text)

        done, last = [], 0
        for code in CODE.finditer(markdown):
            done += [links(markdown[last:code.start()]), code[0]]
            last = code.end()
        return ''.join(done) + links(markdown[last:])

    def write(self, page, front, body=''):
        """Writes a page with its front matter. The body is not a Tera template, so Zola
        is told to leave its braces alone."""
        lines = ['+++']
        extra = dict(front.pop('extra', {}))
        extra['diagrams'] = bool(re.search(r'^[ \t]*```mermaid', body, re.M))
        for key, value in front.items():
            lines.append(f'{key} = {value.isoformat() if isinstance(value, datetime.date) else json.dumps(value)}')
        lines.append('[extra]')
        lines += [f'{key} = {json.dumps(value)}' for key, value in extra.items()]
        lines += ['+++', '{% raw %}', body, '{% endraw %}', '']
        file = self.stage / 'content' / page
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text('\n'.join(lines))

    def home(self):
        text = (self.root / 'README.md').read_text()
        head, *sections = re.split(r'^## ', text, flags=re.M)
        introduction = head.split('</h1>')[-1].strip()
        if not introduction:
            raise Refused('README.md: no introduction before its first section')
        by_title = {section.split('\n', 1)[0].strip(): section for section in sections}
        body = []
        for title in HOME_SECTIONS:
            if title not in by_title:
                raise Refused(f"README.md: no section '{title}', which the home page shows (scripts/build-site.py)")
            body.append(f'## {by_title[title].strip()}')
        summary = re.sub(r'\[([^]]*)\]\([^)]*\)', r'\1', introduction.split('\n\n')[0])
        self.write('_index.md', {'title': 'IoF (Internet of Flags)', 'description': summary,
                                 'template': 'index.html'},
                   self.rewrite('README.md', '\n\n'.join([introduction, *body])))

    def guide(self, source):
        text = (self.root / source).read_text()
        title = re.match(r'# (.+)\n', text)
        if not title:
            raise Refused(f'{source}: does not start with a # title')
        self.write(self.pages[source],
                   {'title': title[1].replace('`', '').strip(), 'template': 'guide.html',
                    'extra': {'source': f'{self.repository}/blob/main/{source}'}},
                   self.rewrite(source, text[title.end():]))

    def post_front_matter(self, source):
        found = re.match(r'\+\+\+\n(.*?)^\+\+\+\n(.*)', (self.root / source).read_text(), re.M | re.S)
        if not found:
            raise Refused(f'{source}: no front matter between two +++ lines')
        try:
            front = tomllib.loads(found[1])
        except tomllib.TOMLDecodeError as error:
            raise Refused(f'{source}: front matter: {error}') from error
        for key, value in front.items():
            if key not in FRONT_MATTER:
                raise Refused(f"{source}: unknown front matter '{key}'; a post has {', '.join(FRONT_MATTER)}")
            # type() and not isinstance(): a date with a time is not a date.
            if type(value) is not FRONT_MATTER[key]:
                raise Refused(f'{source}: {key} must be {KINDS[FRONT_MATTER[key]]}')
        for key in ('title', 'date'):
            if key not in front:
                raise Refused(f'{source}: front matter needs a {key}')
        return front, found[2]

    def build(self):
        for folder in ('templates', 'static'):
            shutil.copytree(self.root / 'site' / folder, self.stage / folder, dirs_exist_ok=True)
        for asset in ASSETS:
            shutil.copyfile(self.root / 'docs' / 'assets' / asset, self.stage / 'static' / asset)
        config = (self.root / 'site' / 'config.toml').read_text()
        (self.stage / 'config.toml').write_text(
            re.sub(r'^base_url = .*$', f'base_url = {json.dumps(self.base_url)}', config, flags=re.M))

        guides = sorted(f'docs/{file.name}' for file in (self.root / 'docs').glob('*.md')
                        if file.name not in NOT_GUIDES)
        for source in guides:
            self.pages[source] = f'guides/{pathlib.Path(source).stem}.md'
        posts = {}
        for file in sorted((self.root / 'site' / 'blog').glob('*.md')):
            source = f'site/blog/{file.name}'
            front, body = self.post_front_matter(source)
            posts[source] = front, body
            if front.get('draft') and not self.drafts:
                self.hidden.add(source)
            else:
                self.pages[source] = f'blog/{file.name}'

        self.home()
        self.write('guides/_index.md', {'title': 'Guides', 'sort_by': 'title', 'template': 'guides.html'})
        for source in guides:
            self.guide(source)
        self.write('blog/_index.md', {'title': 'Blog', 'sort_by': 'date', 'template': 'blog.html'})
        for source, (front, body) in posts.items():
            publish = source not in self.hidden
            body = self.rewrite(source, body, publish)
            if publish:
                self.write(self.pages[source], {**front, 'template': 'post.html'}, body)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split('\n\n')[0])
    parser.add_argument('root', type=pathlib.Path)
    parser.add_argument('stage', type=pathlib.Path)
    parser.add_argument('--base-url', default='')
    parser.add_argument('--drafts', action='store_true')
    args = parser.parse_args()
    config = tomllib.loads((args.root / 'site' / 'config.toml').read_text())
    base_url = (args.base_url or config['base_url']).rstrip('/')
    try:
        Site(args.root, args.stage, base_url, config['extra']['repository'], args.drafts).build()
    except Refused as refusal:
        sys.exit(str(refusal))
    print(base_url)


if __name__ == '__main__':
    main()
