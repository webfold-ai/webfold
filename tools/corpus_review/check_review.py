#!/usr/bin/env python3
"""Source checkpoints for the pinned development fixtures, not a general gold scorer."""
import argparse
from collections import Counter
import hashlib
import json
import re
import sys
from html.parser import HTMLParser
from pathlib import Path
from urllib.parse import urljoin


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def norm(text):
    return ' '.join(text.split())


def prose(text):
    # Fixture-only projection. Literal code and tables have separate checks.
    text = re.sub(r'!?\[([^\]\n]*)\]\([^\n)]*\)', r'\1', text)
    text = re.sub(r'(?m)^\s*(?:#{1,6}\s+|>\s*|[-*+]\s+|\d+\.\s+)', '', text)
    text = text.replace('**', '').replace('`', '')
    return norm(text)


class Node:
    def __init__(self, tag='', attrs=(), line=1):
        self.tag, self.attrs, self.line = tag, dict(attrs), line
        self.children = []

    def text(self, blocks=False):
        result = []
        for child in self.children:
            if isinstance(child, Node):
                text = child.text(blocks)
                if blocks and child.tag in {'div', 'p', 'section', 'article', 'li', 'br'}:
                    text = '\n' + text + '\n'
                result.append(text)
            else:
                result.append(child)
        return ''.join(result)


class Source(HTMLParser):
    VOID = set('area base br col embed hr img input link meta param source track wbr'.split())

    def __init__(self, text):
        super().__init__(convert_charrefs=True)
        self.root = Node()
        self.stack = [self.root]
        self.feed(text)
        self.close()

    def handle_starttag(self, tag, attrs):
        node = Node(tag, attrs, self.getpos()[0])
        self.stack[-1].children.append(node)
        if tag not in self.VOID:
            self.stack.append(node)

    def handle_startendtag(self, tag, attrs):
        node = Node(tag, attrs, self.getpos()[0])
        self.stack[-1].children.append(node)

    def handle_endtag(self, tag):
        for index in range(len(self.stack) - 1, 0, -1):
            if self.stack[index].tag == tag:
                del self.stack[index:]
                break

    def handle_data(self, data):
        self.stack[-1].children.append(data)


def excluded(node):
    # Reviewed fixture policy; no claim of browser visibility or arbitrary HTML conformance.
    attrs = node.attrs
    if node.tag in {'head', 'nav', 'header', 'footer', 'aside', 'script', 'style'}:
        return True
    if 'hidden' in attrs or (attrs.get('aria-hidden') or '').lower() == 'true':
        return True
    classes = set((attrs.get('class') or '').lower().split())
    if classes & {'advert-banner', 'ad-banner', 'cookie-banner', 'cookie-consent'}:
        return True
    style = re.sub(r'\s+', '', attrs.get('style') or '').lower()
    return 'display:none' in style or 'visibility:hidden' in style


def nodes(root):
    for child in root.children:
        if isinstance(child, Node) and not excluded(child):
            yield child
            yield from nodes(child)


def visible_text(node):
    text = []
    for child in node.children:
        if isinstance(child, Node):
            if excluded(child):
                continue
            value = visible_text(child)
            if child.tag in {'p', 'div', 'section', 'li', 'pre', 'h1', 'h2', 'h3', 'tr', 'td', 'th', 'br'}:
                value = '\n' + value + '\n'
            text.append(value)
        else:
            text.append(child)
    return ''.join(text)


def token_quality(html, markdown):
    # Exploratory fixture measure, added after the first comparison. No held-out claim.
    source = visible_text(Source(html).root)
    output = re.sub(r'(?m)^```[^\n]*\n|^```[ \t]*$', '', markdown)
    output = re.sub(r'!?\[([^\]\n]*)\]\([^\n)]*\)', r'\1', output)
    output = re.sub(r'(?m)^\s*\d+\.\s+', '', output)
    expected = Counter(re.findall(r'\w+', source.casefold()))
    actual = Counter(re.findall(r'\w+', output.casefold()))
    shared = sum((expected & actual).values())
    wanted, found = sum(expected.values()), sum(actual.values())
    precision = shared / found if found else (1.0 if not wanted else 0.0)
    recall = shared / wanted if wanted else (1.0 if not found else 0.0)
    f1 = 2 * precision * recall / (precision + recall) if precision + recall else 0.0
    return dict(tokenizer='Unicode word runs after case folding; Markdown links use labels; fence info and list ordinals removed',
                scope='source visibility policy for these fixtures; punctuation and ordering scored separately',
                source_tokens=wanted, output_tokens=found, shared_tokens=shared,
                precision=precision, recall=recall, f1=f1,
                missing=dict(expected - actual), excess=dict(actual - expected))


def source_contract(path, root):
    raw = path.read_bytes()
    tree = Source(raw.decode('utf-8')).root
    visible = list(nodes(tree))
    checks = []
    for node in visible:
        text = node.text(blocks=node.tag != 'pre')
        if node.tag in {'p', 'li'} and norm(text):
            checks.append(dict(kind='ordered_text', text=prose(text), line=node.line))
        elif re.fullmatch(r'h[1-6]', node.tag) and norm(text):
            checks.append(dict(kind='heading', text=prose(text), level=int(node.tag[1]), line=node.line))
        elif node.tag == 'a' and node.attrs.get('href') and norm(text):
            checks.append(dict(kind='link', text=norm(text), target=node.attrs['href'], line=node.line))
        elif node.tag == 'pre':
            children = [n for n in nodes(node) if n.tag == 'code']
            attrs = children[0].attrs if children else node.attrs
            language = next((token.split('-', 1)[1] for token in (attrs.get('class') or '').split()
                             if token.startswith(('language-', 'lang-'))), '')
            checks.append(dict(kind='code', text=text, language=language, line=node.line))
        elif node.tag == 'blockquote' and norm(text):
            checks.append(dict(kind='quote', text=prose(text), line=node.line))
        elif node.tag == 'table':
            rows = []
            for row in nodes(node):
                if row.tag == 'tr':
                    cells = [prose(n.text()) for n in row.children if isinstance(n, Node) and n.tag in {'td', 'th'}]
                    if cells:
                        rows.append(cells)
            checks.append(dict(kind='table', rows=rows, line=node.line))
    # The malformed fixture has prose outside complete paragraph elements.
    if not checks:
        text = prose(visible_text(tree))
        checks.append(dict(kind='ordered_text', text=text, line=1) if text
                      else dict(kind='empty', line=1))
    return dict(fixture=path.relative_to(root).as_posix(), source_sha256=sha(raw), checks=checks)


def make_contracts(root):
    paths = sorted(p for p in root.rglob('*.html') if p.with_suffix('.meta.json').is_file())
    require(len(paths) == 54, 'the reviewed corpus must contain 54 paired fixtures')
    return dict(schema=1, checkpoint_version=2,
                basis='AI-authored source fixture checkpoints with reviewed v2 structure rules; not human gold',
                scope='pinned development corpus; finite headings/prose/links/code/quotes/tables',
                normalisation='case-sensitive Unicode whitespace for prose; ordered headings; rows within one Markdown table; literal code with required terminal LF; URL joining for links',
                source_policy='retain visible page-purpose content; exclude fixture head/nav/header/footer/aside/advert/hidden regions',
                cases=[source_contract(p, root) for p in paths])


def table_rows(markdown):
    rows = []
    for line in markdown.splitlines():
        line = line.strip()
        if line.startswith('|') and line.endswith('|'):
            cells = [prose(c.replace('\\|', '|')) for c in re.split(r'(?<!\\)\|', line)[1:-1]]
            if cells and not all(re.fullmatch(r':?-{3,}:?', c) for c in cells):
                rows.append(cells)
    return rows


def evaluate(markdown, base, checks, version=1):
    text = prose(markdown)
    cursor = 0
    heading_cursor = 0
    results = []
    for check in checks:
        kind = check['kind']
        if kind == 'ordered_text':
            found = text.find(check['text'], cursor)
            passed = found >= 0
            if passed:
                cursor = found + len(check['text'])
        elif kind == 'heading':
            headings = [(len(m[1]), prose(m[2])) for m in re.finditer(r'(?m)^\s*(#{1,6})\s+(.+)$', markdown)]
            target = (check['level'], check['text'])
            if version >= 2:
                found = next((i for i in range(heading_cursor, len(headings)) if headings[i] == target), None)
                passed = found is not None
                if passed:
                    heading_cursor = found + 1
            else:
                passed = target in headings
        elif kind == 'link':
            links = re.findall(r'(?<!!)\[([^\]\n]*)\]\(([^\n)]*)\)', markdown)
            passed = any(norm(label) == check['text'] and urljoin(base, target) == urljoin(base, check['target'])
                         for label, target in links)
        elif kind == 'code':
            fences = re.findall(r'(?m)^```([^\n]*)\n(.*?)\n```[ \t]*$', markdown, re.S)
            if version >= 2:
                fences = re.findall(r'(?ms)^```([^\n]*)\n(.*?)^```[ \t]*$', markdown)
                literal = check['text']
                literal = literal if not literal or literal.endswith('\n') else literal + '\n'
                passed = any(language == check['language'] and body == literal
                             for language, body in fences)
            else:
                passed = any(language == check['language'] and body.strip('\n') == check['text'].strip('\n')
                             for language, body in fences)
        elif kind == 'quote':
            quoted = '\n'.join(line.lstrip()[1:].lstrip() for line in markdown.splitlines() if line.lstrip().startswith('>'))
            passed = check['text'] in prose(quoted)
        elif kind == 'table':
            actual = table_rows(markdown)
            wanted = check['rows']
            passed = any(actual[i:i + len(wanted)] == wanted for i in range(len(actual) - len(wanted) + 1)) if wanted else False
            # Adjacent rows and a separator distinguish a Markdown table from pipe prose.
            groups = re.findall(r'(?m)^\|[^\n]+\|\n\|(?:\s*:?-{3,}:?\s*\|)+\n(?:\|[^\n]+\|(?:\n|$))+', markdown)
            if version >= 2:
                passed = any(any(rows[i:i + len(wanted)] == wanted for i in range(len(rows) - len(wanted) + 1))
                             for rows in map(table_rows, groups)) if wanted else False
            else:
                passed = passed and bool(groups)
        elif kind == 'empty':
            passed = not markdown.strip()
        else:
            raise ValueError(f'unknown checkpoint {kind}')
        results.append(dict(kind=kind, source_line=check['line'], passed=bool(passed), expected=check))
    return results


def artifact(root, receipt):
    path = (root / receipt['path']).resolve()
    require(path.is_relative_to(root.resolve()), 'artifact escapes capture root')
    data = path.read_bytes()
    require(sha(data) == receipt['sha256'], f'hash differs: {receipt["path"]}')
    require(len(data) == receipt['bytes'], f'byte count differs: {receipt["path"]}')
    return data


def review(capture, contracts, recapture_path=None):
    root = capture.parent
    manifest = json.loads(capture.read_text())
    require(manifest['schema'] == 1 and contracts['schema'] == 1, 'unsupported schema')
    require(contracts.get('checkpoint_version', 1) in (1, 2), 'unsupported checkpoint version')
    cases = manifest['cases']
    expected = {r['fixture']: r for r in contracts['cases']}
    require(len(expected) == len(cases) == 54, 'source/capture coverage must be 54')
    require({r['fixture'] for r in cases} == set(expected), 'source/capture fixture identity differs')
    # Bound before scored: a drifted or foreign recapture refuses the run, not the verdict.
    recapture = None
    if recapture_path is not None:
        require(recapture_path.is_file(), f'missing recapture report: {recapture_path}')
        recapture = recapture_verdict(json.loads(recapture_path.read_text()),
                                      sha(capture.read_bytes()), len(cases))
    rows = []
    for case in cases:
        contract = expected[case['fixture']]
        source = artifact(root, case['input'])
        require(sha(source) == contract['source_sha256'], 'contract source hash differs')
        arms = {}
        for tool in ('webfold', 'html-extractor'):
            arm = case['arms'][tool]
            markdown = artifact(root, arm['output']).decode('utf-8')
            checks = evaluate(markdown, case['base_url'], contract['checks'], contracts.get('checkpoint_version', 1))
            success = arm['status'] == 'ok' and arm['exit_code'] == 0
            arms[tool] = dict(success=success, passed=sum(c['passed'] for c in checks), total=len(checks),
                              all_passed=success and all(c['passed'] for c in checks), checks=checks,
                              token_quality=token_quality(source.decode('utf-8'), markdown))
        rows.append(dict(fixture=case['fixture'], source_sha256=contract['source_sha256'], arms=arms))
    summary = {tool: dict(fixtures=54, perfect=sum(r['arms'][tool]['all_passed'] for r in rows),
                         passed=sum(r['arms'][tool]['passed'] for r in rows),
                         total=sum(r['arms'][tool]['total'] for r in rows),
                         nonempty_text_fixtures=sum(r['arms'][tool]['token_quality']['source_tokens'] > 0 for r in rows),
                         token_complete=sum(r['arms'][tool]['token_quality']['f1'] == 1.0 for r in rows))
               for tool in ('webfold', 'html-extractor')}
    outcomes = {label: 0 for label in ('both_pass', 'webfold_only_pass', 'comparator_only_pass', 'both_fail')}
    for row in rows:
        a, b = (row['arms'][t]['all_passed'] for t in ('webfold', 'html-extractor'))
        outcomes['both_pass' if a and b else 'webfold_only_pass' if a else 'comparator_only_pass' if b else 'both_fail'] += 1
    return dict(schema=1, evidence_grade='tested', basis=contracts['basis'],
                capture_sha256=sha(capture.read_bytes()), contracts_sha256=sha(json.dumps(contracts, sort_keys=True).encode()),
                recapture=recapture,
                scope='declared source checkpoints; not full-output precision, human annotation or service evaluation',
                exploratory_tokens='source token multiset check added after initial output inspection; not a preregistered metric',
                summary=summary, checkpoint_outcomes=outcomes, rows=rows)


def recapture_verdict(report, capture_sha, cases):
    """Bind a review verdict to an `audit_recapture.py` report for this capture.

    The archived capture is a witness only for the source set it recorded. `audit_recapture.py`
    re-earns it for the current tree by re-converting the frozen inputs and comparing the archived
    output bytes; this refuses a review that is not backed by that comparison, and refuses it by
    name when the comparison drifted.
    """
    require(isinstance(report, dict) and report.get('schema') == 1, 'unsupported recapture report schema')
    require(report.get('arm') == 'webfold', 'recapture report is not for the webfold arm')
    drifted = report.get('archived_bytes_drifted')
    require(isinstance(drifted, list), 'recapture report has no archived_bytes_drifted list')
    require(report.get('capture_sha256') == capture_sha,
            f'recapture report binds capture {report.get("capture_sha256")!r}, not this --capture; '
            're-run tools/corpus_review/audit_recapture.py')
    require(report.get('cases') == cases, 'recapture report case count differs from the capture')
    if drifted:
        raise ValueError('archived_bytes_drifted: ' + ', '.join(
            row['fixture'] if isinstance(row, dict) else str(row) for row in drifted))
    require(report.get('archived_bytes_identical') == cases,
            f'recapture verified {report.get("archived_bytes_identical")} of {cases} cases')
    require(report.get('evidence_grade') == 'tested', 'recapture report is not grade tested')
    return dict(capture=report.get('capture'), cases=report['cases'],
                archived_bytes_identical=report['archived_bytes_identical'],
                archived_bytes_drifted=drifted, stdout_relation=report.get('stdout_relation', {}).get('observed'),
                binary_sha256=(report.get('binary') or {}).get('sha256'),
                bounded_to='the capture, re-earned from the current sources')


def controls():
    checks = [dict(kind='ordered_text', text='First paragraph.', line=1),
              dict(kind='ordered_text', text='Second paragraph.', line=2),
              dict(kind='heading', text='Title', level=2, line=3),
              dict(kind='link', text='Read', target='/right', line=4),
              dict(kind='code', text='x = 1\n  y = 2', language='python', line=5),
              dict(kind='table', rows=[['Name', 'Value'], ['One', '1']], line=6),
              dict(kind='quote', text='Quoted source.', line=7)]
    clean = 'First paragraph.\n\nSecond paragraph.\n\n## Title\n\n[Read](https://fixture.test/right)\n\n```python\nx = 1\n  y = 2\n```\n\n| Name | Value |\n| --- | --- |\n| One | 1 |\n\n> Quoted source.'
    require(all(r['passed'] for r in evaluate(clean, 'https://fixture.test/', checks, 2)), 'clean control failed')
    mutants = {'reordered': clean.replace('First paragraph.', 'TEMP').replace('Second paragraph.', 'First paragraph.').replace('TEMP', 'Second paragraph.'),
               'missing_prose': clean.replace('Second paragraph.', ''),
               'heading_level': clean.replace('## Title', '# Title'),
               'link_target': clean.replace('/right)', '/wrong)'),
               'code_indent': clean.replace('  y = 2', 'y = 2'),
               'code_extra_blank': clean.replace('  y = 2\n```', '  y = 2\n\n```'),
               'table_cell': clean.replace('| One | 1 |', '| One | 2 |'),
               'table_empty_column': clean.replace('| Name | Value |', '| | Name | Value |'),
               'table_spacing': clean.replace('|\n|', '|\n\n|'),
               'quote_marker': clean.replace('> Quoted source.', 'Quoted source.'), 'blank': ''}
    for name, markdown in mutants.items():
        require(not all(r['passed'] for r in evaluate(markdown, 'https://fixture.test/', checks, 2)), f'{name} mutant accepted')
        print(f'PASS: {name} output fault rejected')
    heading_checks = [dict(kind='heading', text=name, level=1, line=i) for i, name in enumerate(('First', 'Second'), 1)]
    require(all(r['passed'] for r in evaluate('# First\n\n# Second', '', heading_checks, 2)), 'heading clean failed')
    require(not all(r['passed'] for r in evaluate('# Second\n\n# First', '', heading_checks, 2)), 'heading reorder accepted')
    table_check = [dict(kind='table', rows=[['A', 'B'], ['One', '1'], ['Two', '2']], line=1)]
    whole = '| A | B |\n| --- | --- |\n| One | 1 |\n| Two | 2 |'
    split = '| A | B |\n| --- | --- |\n| One | 1 |\n\n| X | Y |\n| --- | --- |\n| Two | 2 |'
    require(all(r['passed'] for r in evaluate(whole, '', table_check, 2)), 'table clean failed')
    require(not all(r['passed'] for r in evaluate(split, '', table_check, 2)), 'split table accepted')
    print('PASS: reordered headings and split table faults rejected')
    for literal in ('', 'x', 'x\n', '\nx\n\n', '  x\n'):
        body = literal if not literal or literal.endswith('\n') else literal + '\n'
        check = [dict(kind='code', text=literal, language='', line=1)]
        require(evaluate('```\n' + body + '```', '', check, 2)[0]['passed'], 'literal code clean failed')
        require(not evaluate('```\n' + body + '\n```', '', check, 2)[0]['passed'], 'literal extra LF accepted')
    source = '<p>Alpha beta</p><p>Gamma delta</p>'
    for name, output in [('blank_tokens', ''), ('appended_junk', 'Alpha beta Gamma delta JUNK'),
                         ('duplicate_prose', 'Alpha beta Gamma delta Alpha beta')]:
        require(token_quality(source, output)['f1'] < 1.0, f'{name} token fault accepted')
        print(f'PASS: {name} token fault rejected')
    require(token_quality(source, 'Alpha beta\n\nGamma delta')['f1'] == 1.0, 'clean token control failed')
    # These checkpoints deliberately do not claim precision/duplication coverage.
    require(all(r['passed'] for r in evaluate(clean, 'https://fixture.test/', checks, 2)), 'clean restoration failed')
    print('PASS: thirteen structure/prose and three token faults rejected and clean restored')
    # A review bound to a drifted or foreign recapture report must be refused before it is scored.
    bound = dict(schema=1, arm='webfold', evidence_grade='tested', capture='corpus/final/manifest.json',
                 capture_sha256='a' * 64, cases=2, archived_bytes_identical=2, archived_bytes_drifted=[])
    require(recapture_verdict(bound, 'a' * 64, 2)['archived_bytes_drifted'] == [], 'clean recapture refused')
    for name, fault in [('archived_bytes_drifted', dict(bound, archived_bytes_identical=1,
                                                        archived_bytes_drifted=[dict(fixture='articles/x_001')])),
                        ('foreign-capture', dict(bound, capture_sha256='b' * 64)),
                        ('incomplete', dict(bound, archived_bytes_identical=1)),
                        ('ungraded', dict(bound, evidence_grade='model')),
                        ('wrong-arm', dict(bound, arm='html-extractor')),
                        ('malformed', dict(bound, schema=2))]:
        try:
            recapture_verdict(fault, 'a' * 64, 2)
        except ValueError as error:
            print(f'PASS: {name} recapture fault rejected: {error}')
        else:
            raise ValueError(f'{name} recapture fault accepted')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--make-contracts', type=Path)
    parser.add_argument('--contracts', type=Path)
    parser.add_argument('--capture', type=Path)
    parser.add_argument('--report', type=Path)
    parser.add_argument('--recapture', type=Path,
                        help='audit_recapture.py report that binds this capture to the current sources; '
                             'refuses the review when archived_bytes_drifted is non-empty')
    parser.add_argument('--controls', action='store_true')
    parser.add_argument('--require-webfold-pass', action='store_true')
    args = parser.parse_args()
    try:
        if args.controls:
            controls()
        elif args.make_contracts:
            require(args.contracts is not None, '--contracts destination required')
            args.contracts.parent.mkdir(parents=True, exist_ok=True)
            args.contracts.write_text(json.dumps(make_contracts(args.make_contracts), indent=2, ensure_ascii=False) + '\n')
        else:
            require(args.capture is not None and args.contracts is not None, '--capture and --contracts required')
            report = review(args.capture, json.loads(args.contracts.read_text()), args.recapture)
            if args.report:
                args.report.parent.mkdir(parents=True, exist_ok=True)
                args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
            summary = dict(summary=report['summary'], checkpoint_outcomes=report['checkpoint_outcomes'])
            if report['recapture'] is not None:
                summary['recapture'] = report['recapture']
            print(json.dumps(summary))
            if args.require_webfold_pass:
                require(report['summary']['webfold']['perfect'] == 54, 'Webfold source checkpoints failed')
                require(report['summary']['webfold']['token_complete'] == 54, 'Webfold exploratory source token check failed')
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f'REVIEW FAIL: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
