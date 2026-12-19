import glob, os, re, sys, unicodedata
from fontTools import subset
from fontTools.ttLib import TTFont

src, out = sys.argv[1], sys.argv[2]
lists = glob.glob(os.path.expanduser('~/.cargo/git/checkouts/monero-wallet-util-*/*/'))[0]


def words(path):
    return re.findall(r'"([^"]+)"', open(lists + path).read())


simplified = ['seed/src/words/zh.rs', 'seed/src/words/ja.rs', 'polyseed/src/words/ja.rs', 'polyseed/src/words/ko.rs', 'polyseed/src/words/zh_simplified.rs', 'polyseed/src/words/zh_traditional.rs']
needed = {
    'NotoSansCJKsc-Regular.otf': 'NotoSansCJKsc-Subset.otf',
    'NotoSansCJKtc-Regular.otf': 'NotoSansCJKtc-Subset.otf',
}
chars = {
    'NotoSansCJKsc-Subset.otf': set(''.join(unicodedata.normalize('NFC', w) for p in simplified for w in words(p))),
    'NotoSansCJKtc-Subset.otf': set(''.join(words('polyseed/src/words/zh_traditional.rs'))),
}
for name, target in needed.items():
    opts = subset.Options()
    opts.layout_features = ['*']
    opts.name_IDs = ['*']
    opts.name_languages = ['*']
    opts.notdef_outline = True
    opts.hinting = False
    font = subset.load_font(os.path.join(src, name), opts)
    cutter = subset.Subsetter(opts)
    cutter.populate(text=''.join(sorted(chars[target])))
    cutter.subset(font)
    subset.save_font(font, os.path.join(out, target), opts)
    missing = [c for c in chars[target] if ord(c) not in TTFont(os.path.join(out, target)).getBestCmap()]
    print(target, len(chars[target]), 'characters, missing', len(missing))

others = set(''.join(words('polyseed/src/words/zh_simplified.rs') + words('seed/src/words/zh.rs')))
only = set(''.join(words('polyseed/src/words/zh_traditional.rs'))) - others
open(os.path.join(out, '../words/zh-traditional-only.txt'), 'w').write(''.join(sorted(only)) + '\n')
