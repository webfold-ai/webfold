import json,sys,time,hashlib,urllib.request,os
m=json.load(open('/home/user/bench/demo/au-public-docs/data/documents-meta.json'))
UA="webfold-demo-research/0.1 (public-documents provenance demo; contact via repository webfold-ai/webfold-bench)"
out='/home/user/au-fixtures/raw'
want=[k for k in m if k.endswith('.doc')]
want+=['F2006B00784_1981-06-09_r0_pdf.pdf','F2006B00783_1980-03-27_r0_pdf.pdf','F2006B00779_1961-04-27_r0_pdf.pdf']
want+=['C1905A00015_2015-05-27_r0_word.docx','C1905A00015_2016-10-21_r0_word.docx','C1905A00015_2020-10-01_r0_word.docx','F2016L00706_2020-02-11_r0_word.docx','F2016L00706_2024-10-29_r0_word.docx','F2017L01006_2017-08-09_r0_word.docx','F2017L01006_2017-08-17_r0_word.docx','F2017L01041_2017-08-16_r0_word.docx']
want+=[k for k in m if k.endswith('_epub.epub') and k in set("""C1905A00015_2020-10-01_r0_epub.epub C2015Q00096_2015-06-18_r0_epub.epub F2005L03411_2005-11-15_r0_epub.epub F2006B00779_1961-04-27_r0_epub.epub F2006B00779_1981-06-16_r0_epub.epub F2006B00783_1980-03-27_r0_epub.epub F2015L01249_2015-08-11_r0_epub.epub F2015L02028_2015-12-16_r0_epub.epub F2016L00706_2016-05-09_r0_epub.epub F2016L00706_2020-02-11_r0_epub.epub F2016L00706_2024-10-29_r0_epub.epub F2016N00003_2016-04-11_r0_epub.epub F2016N00003_2026-04-10_r0_epub.epub F2016N00003_2026-04-10_r1_epub.epub F2017L01006_2017-08-17_r0_epub.epub F2018L01114_2018-08-14_r0_epub.epub F2020L00098_2020-02-07_r0_epub.epub F2020L00109_2020-02-10_r0_epub.epub F2026L01090_2026-08-21_r0_epub.epub""".split())]
want+=['cpi-sep-2026_640101.xlsx']
bad=[]
for k in want:
    dst=os.path.join(out,k)
    if os.path.exists(dst): continue
    time.sleep(1.2)
    try:
        d=urllib.request.urlopen(urllib.request.Request(m[k]['source_url'],headers={"User-Agent":UA}),timeout=60).read()
    except Exception as e:
        print('FAIL',k,e); bad.append(k); continue
    h=hashlib.sha256(d).hexdigest()
    if h!=m[k]['sha256']: print('HASH DIFF',k,h[:12],m[k]['sha256'][:12])
    open(dst,'wb').write(d)
print(len(want),'wanted; failures',len(bad))
