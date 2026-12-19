import ctypes, hashlib, json, os, re, shutil, subprocess, sys, tempfile, time, unicodedata, urllib.request

RIG, TOOL = sys.argv[1], sys.argv[2]
PORT = 28097
ORDER = 2**252 + 27742317777372353535851937790883648493
ROUNDS = 4


def hollow(phrases):
    text = ''.join(f'{i}\t{p}\n' for i, p in enumerate(phrases))
    out = subprocess.run([TOOL], input=text, capture_output=True, text=True, check=True).stdout

    return [line.split('\t')[1:] for line in out.splitlines()]


def call(method, params):
    body = json.dumps({'jsonrpc': '2.0', 'id': 0, 'method': method, 'params': params}).encode()
    req = urllib.request.Request(f'http://127.0.0.1:{PORT}/json_rpc', body, {'Content-Type': 'application/json'})
    reply = json.load(urllib.request.urlopen(req, timeout=60))
    if 'error' in reply:
        raise RuntimeError(reply['error'])

    return reply['result']


def official(folder):
    made = []
    langs = call('get_languages', {})['languages']
    for lang in langs:
        for n in range(ROUNDS):
            call('create_wallet', {'filename': f'{langs.index(lang)}-{n}', 'password': 'x', 'language': lang})
            phrase = call('query_key', {'key_type': 'mnemonic'})['key']
            spend = call('query_key', {'key_type': 'spend_key'})['key']
            made.append((lang, phrase, spend, call('get_address', {})['address']))

    return made


def check_classic():
    folder = tempfile.mkdtemp(prefix='phrases-', dir=RIG)
    args = ['--offline', '--disable-rpc-login', '--rpc-bind-port', str(PORT), '--wallet-dir', folder, '--log-file', f'{folder}/log']
    proc = subprocess.Popen([f'{RIG}/monero/monero-wallet-rpc', *args], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(60):
            try:
                call('get_version', {})
                break
            except OSError:
                time.sleep(0.5)
        made = official(folder)
    finally:
        proc.terminate()
        proc.wait()
        shutil.rmtree(folder)

    bad = []
    for (lang, _, spend, address), got in zip(made, hollow([m[1] for m in made])):
        if got[:2] != [spend, address]:
            bad.append(f'{lang}: {got[0] if got == ["refused"] else "different wallet"}')

    print(f'classic: {len(made)} phrases from monero-wallet-rpc in {len(made) // ROUNDS} languages, {len(bad)} problems')
    return bad


RAND = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_size_t)
KDF = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t, ctypes.c_uint64, ctypes.c_void_p, ctypes.c_size_t)
WIPE = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_size_t)
NORM = ctypes.CFUNCTYPE(ctypes.c_size_t, ctypes.c_char_p, ctypes.c_void_p)


class Deps(ctypes.Structure):
    _fields_ = [('rand', RAND), ('kdf', KDF), ('wipe', WIPE), ('nfc', NORM), ('nfkd', NORM), ('time', ctypes.c_void_p), ('alloc', ctypes.c_void_p), ('free', ctypes.c_void_p)]


def norm(form):
    def run(text, out):
        raw = unicodedata.normalize(form, text.decode()).encode()
        ctypes.memmove(out, raw + b'\0', len(raw) + 1)
        return len(raw)

    return NORM(run)


def kdf(pw, pwlen, salt, saltlen, rounds, key, keylen):
    out = hashlib.pbkdf2_hmac('sha256', ctypes.string_at(pw, pwlen), ctypes.string_at(salt, saltlen), rounds, keylen)
    ctypes.memmove(key, out, keylen)


def check_polyseed():
    lib = ctypes.CDLL(f'{RIG}/polyseed-ref/libpolyseed.so')
    deps = Deps(RAND(lambda p, n: ctypes.memmove(p, os.urandom(n), n) and None), KDF(kdf), WIPE(lambda p, n: ctypes.memset(p, 0, n) and None), norm('NFC'), norm('NFKD'), None, None, None)
    lib.polyseed_inject(ctypes.byref(deps))
    lib.polyseed_get_lang.restype = ctypes.c_void_p
    lib.polyseed_get_lang_name_en.restype = ctypes.c_char_p
    lib.polyseed_get_lang_name_en.argtypes = [ctypes.c_void_p]
    lib.polyseed_get_birthday.restype = ctypes.c_uint64
    lib.polyseed_get_birthday.argtypes = [ctypes.c_void_p]
    lib.polyseed_encode.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int, ctypes.c_char_p]
    lib.polyseed_encode.restype = ctypes.c_size_t
    lib.polyseed_keygen.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_size_t, ctypes.c_char_p]
    made = []
    for idx in range(lib.polyseed_get_num_langs()):
        lang = lib.polyseed_get_lang(idx)
        for _ in range(ROUNDS):
            seed = ctypes.c_void_p()
            assert lib.polyseed_create(0, ctypes.byref(seed)) == 0
            words, key = ctypes.create_string_buffer(576), ctypes.create_string_buffer(32)
            lib.polyseed_encode(seed, lang, 0, words)
            lib.polyseed_keygen(seed, 0, 32, key)
            spend = (int.from_bytes(key.raw, 'little') % ORDER).to_bytes(32, 'little').hex()
            made.append((lib.polyseed_get_lang_name_en(lang).decode(), words.value.decode(), spend, str(lib.polyseed_get_birthday(seed))))

    bad = []
    for (lang, _, spend, born), got in zip(made, hollow([m[1] for m in made])):
        if len(got) != 3 or got[0] != spend or got[2] != born:
            bad.append(f'{lang}: {got[0] if got == ["refused"] else "different wallet"}')

    print(f'polyseed: {len(made)} phrases from the reference library in {len(made) // ROUNDS} languages, {len(bad)} problems')
    return bad


problems = check_classic() + check_polyseed()
print('\n'.join(sorted(set(problems))))
sys.exit(bool(problems))
