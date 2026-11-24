"""Finite observations on frozen captures, not a quality scorer or new gold."""
from pathlib import Path
import json
from html.parser import HTMLParser

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent / 'root'
checks = []
def record(name, condition):
    assert condition, name
    checks.append({'name': name, 'passed': True, 'grade': 'tested'})
def output(track, case, arm, phase='after'):
    return (HERE / track / f'{case:04}' / f'{phase}-{arm}.md').read_text()
def visible(track, case):
    return (ROOT / track / f'{case:04}' / 'after-visible.txt').read_text()
class Headings(HTMLParser):
    def __init__(self):
        super().__init__(); self.active = False; self.text = []; self.headings = []
    def handle_starttag(self, tag, attrs):
        if tag == 'h1': self.active = True; self.text = []
    def handle_data(self, data):
        if self.active: self.text.append(data)
    def handle_endtag(self, tag):
        if tag == 'h1': self.headings.append(''.join(self.text)); self.active = False
h = Headings(); h.feed((ROOT / 'atomic/0008/after.html').read_text()); title = h.headings[0]
record('8 source h1 body retained without heading marker in Webfold', title in output('atomic',8,'webfold') and '# '+title not in output('atomic',8,'webfold'))
record('8 source h1 body retains heading marker in comparator', '# '+title in output('atomic',8,'html-extractor'))
for arm in ['webfold','html-extractor']:
    record('155 '+arm+' retains minimal article body', 'No Change-log' in output('late',155,arm))
    record('295 '+arm+' empty despite visible documentation', output('late',295,arm)=='' and 'This resource represents an eCloud Floating IP.' in visible('late',295))
    record('457 '+arm+' retains ordered preparation text', output('late',457,arm).index('Wash all ingredients thoroughly.') < output('late',457,arm).index('Blend until smooth.') < output('late',457,arm).index('Serve immediately.'))
    record('651 '+arm+' omits requested product price', '3.99' not in output('late',651,arm) and '3.99' in visible('late',651))
    record('865 '+arm+' omits first catalogue name and price', 'KOLDER KADDY 4CP NEOPRENE' not in output('late',865,arm) and '$2.15' not in output('late',865,arm) and 'KOLDER KADDY 4CP NEOPRENE' in visible('late',865))
    record('39 frame '+arm+' retains properties events and SCSS', all(x in output('frames',39,arm) for x in ['time_24hr','min_time','max_time','readonly','timeChange',"@use '@kws3/ui/styles/Timepicker.scss' with ("]))
    record('897 '+arm+' retains capability paragraph', 'Finding value in vacancy and reimagining existing structures' in output('late',897,arm))
six = ['Understand how distributed ledgers','Learn Solidity, Vyper','Explore Web3 protocols, yield strategies','Master smart contract auditing','Dive into rollups, sidechains','Learn about non-fungible tokens']
record('698 Webfold retains six curriculum descriptions', all(x in output('atomic',698,'webfold') for x in six))
record('698 comparator omits six curriculum descriptions', all(x not in output('atomic',698,'html-extractor') for x in six))
(HERE/'check-observations.json').write_text(json.dumps({'schema':1,'scope':'Finite observed-output checkpoints; passing these does not establish page correctness or independent gold.', 'checks':checks,'count':len(checks)},indent=2)+'\n')
print(f'{len(checks)} finite observations passed')
