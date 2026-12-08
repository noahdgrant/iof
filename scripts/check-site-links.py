#!/usr/bin/env python3
"""Checks a built website: every link and file under its base URL is there, with the
heading its fragment names, and no page loads anything from another site, so it carries
no third-party analytics or tracking. Links a reader follows to other sites are not
fetched. Prints each problem and exits 1, or prints a count and exits 0.

Usage: check-site-links.py <built site> <base URL>
"""
import html.parser
import pathlib
import sys
import urllib.parse


class Page(html.parser.HTMLParser):
    def __init__(self):
        super().__init__()
        self.ids = set()
        # (URL, whether the browser loads it without being asked)
        self.links = []

    def handle_starttag(self, tag, attributes):
        attributes = dict(attributes)
        if attributes.get('id'):
            self.ids.add(attributes['id'])
        for name in ('href', 'src', 'srcset', 'poster', 'data'):
            value = attributes.get(name)
            if not value:
                continue
            loaded = tag != 'a' and not (tag == 'link' and attributes.get('rel') == 'canonical')
            urls = [part.split()[0] for part in value.split(',') if part.split()] if name == 'srcset' else [value]
            self.links += [(url, loaded) for url in urls]


def read(file):
    page = Page()
    page.feed(file.read_text())
    return page


def main(site, base_url):
    site = pathlib.Path(site).resolve()
    base = urllib.parse.urlsplit(base_url.rstrip('/') + '/')
    pages = {file: read(file) for file in sorted(site.rglob('*.html'))}
    problems, checked = [], 0
    for file, page in pages.items():
        name = file.relative_to(site).as_posix()
        here = urllib.parse.urljoin(base.geturl(), name.removesuffix('index.html'))
        for url, loaded in page.links:
            absolute = urllib.parse.urlsplit(urllib.parse.urljoin(here, url))
            if absolute.scheme == 'mailto':
                continue
            inside = absolute.netloc == base.netloc and (absolute.path + '/').startswith(base.path)
            if not inside:
                if loaded:
                    problems.append(f'{name}: loads {url} from another site')
                continue
            checked += 1
            target = (site / urllib.parse.unquote(absolute.path[len(base.path):])).resolve()
            if target.is_dir():
                target = target / 'index.html'
            if not target.is_relative_to(site) or not target.is_file():
                problems.append(f'{name}: broken link {url}')
            elif absolute.fragment and urllib.parse.unquote(absolute.fragment) not in pages.get(target, Page()).ids:
                problems.append(f'{name}: no such heading: {url}')
    if problems:
        print('\n'.join(problems), file=sys.stderr)
        return 1
    print(f'site: {len(pages)} pages, {checked} internal links hold')
    return 0


if __name__ == '__main__':
    if len(sys.argv) != 3:
        sys.exit('usage: check-site-links.py <built site> <base URL>')
    sys.exit(main(*sys.argv[1:]))
