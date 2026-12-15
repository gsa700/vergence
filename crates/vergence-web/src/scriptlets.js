// Protection's scriptlets (Protection milestone 2): each run in a page's
// own world before its scripts, by a filter list's rule, with the rule's
// arguments as strings. Written from what each is documented to do in
// uBlock Origin's wiki, never from its code (which is GPL-3.0 only).
//
// The file is cut at its markers: `// @helpers` is put before every page's
// calls, and each `// @scriptlet <name>` section only when a rule calls it
// (vergence-web scriptlets.rs). Each section defines `S['<name>']`. A
// scriptlet that throws is caught where it is called: it never breaks the
// page.

// @helpers
const S = {};
const W = window;
// Debugging only (VERGENCE_WEB_DEBUG=1): a line on the page's console.
const note = (...a) => { if (DEBUG) { try { console.log('[vergence scriptlet]', ...a); } catch (e) {} } };
// A rule's text pattern: `/re/flags` a regular expression, `!x` the
// opposite of x (where a scriptlet allows it), empty matching everything,
// anything else matched as plain text anywhere in the subject.
const pattern = (p, negatable) => {
    p = p === undefined ? '' : String(p);
    let not = false;
    if (negatable && p.startsWith('!')) { not = true; p = p.slice(1); }
    let test;
    const m = /^\/(.+)\/([dgimsuvy]*)$/s.exec(p);
    if (p === '') test = () => true;
    else if (m) { let re; try { re = new RegExp(m[1], m[2].replace(/[gy]/g, '')); } catch (e) { re = null; } test = (s) => re !== null && re.test(String(s)); }
    else test = (s) => String(s).includes(p);
    return not ? (s) => !test(s) : test;
};
// A pattern for String.replace: `/re/flags` as written (g kept), else every
// occurrence of the plain text.
const replacer = (p) => {
    const m = /^\/(.+)\/([dgimsuvy]*)$/s.exec(p);
    if (m) { try { return new RegExp(m[1], m[2]); } catch (e) { return null; } }
    return new RegExp(p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'g');
};
// The values `set-constant` and its kin may set.
const constant = (v) => {
    switch (v) {
        case 'undefined': return undefined;
        case 'false': return false;
        case 'true': return true;
        case 'null': return null;
        case "''": case '': return '';
        case 'noopFunc': return function () {};
        case 'trueFunc': return function () { return true; };
        case 'falseFunc': return function () { return false; };
        case 'emptyArr': case '[]': return [];
        case 'emptyObj': case '{}': return {};
        case 'emptyStr': return '';
        case 'noopCallbackFunc': return function () { return function () {}; };
        default: {
            if (/^-?\d+$/.test(v) && Math.abs(Number(v)) <= 0x7FFF) return Number(v);
            throw new Error('not a value a scriptlet sets: ' + v);
        }
    }
};
// Runs `at(owner, prop)` for the last name of a dotted chain once its owner
// exists, waiting on each missing link with a setter that carries on when it
// is assigned an object.
const onChain = (chain, at) => {
    const go = (owner, names) => {
        const name = names[0];
        if (names.length === 1) { at(owner, name); return; }
        const rest = names.slice(1);
        const v = owner[name];
        if (v !== null && (typeof v === 'object' || typeof v === 'function')) { go(v, rest); return; }
        let held = v;
        try {
            Object.defineProperty(owner, name, {
                configurable: true,
                enumerable: true,
                get() { return held; },
                set(nv) {
                    held = nv;
                    if (nv !== null && (typeof nv === 'object' || typeof nv === 'function')) go(nv, rest);
                },
            });
        } catch (e) {}
    };
    go(W, chain.split('.'));
};
// A request's properties matched against `propsToMatch`: space-separated
// `name:pattern` pairs, a bare pattern being the address's.
const propsMatch = (props, details) => {
    if (!props) return true;
    for (const part of String(props).split(/\s+/).filter(Boolean)) {
        const i = part.indexOf(':');
        const named = i > 0 && /^[a-z]+$/i.test(part.slice(0, i));
        const key = named ? part.slice(0, i) : 'url';
        const want = named ? part.slice(i + 1) : part;
        if (!pattern(want)(details[key] === undefined ? '' : details[key])) return false;
    }
    return true;
};
// The arguments after a scriptlet's own: `name, value` pairs.
const extra = (args) => {
    const o = {};
    for (let i = 0; i + 1 < args.length; i += 2) o[args[i]] = args[i + 1];
    return o;
};
// Removes `paths` (space-separated) from a parsed JSON value, if every one
// of `needles` (space-separated) is present: dotted names, `*` any key, `[]`
// every element of an array, `[-]` an array's elements removed where the
// rest of the path is present in them. Returns whether it pruned.
const has = (o, names) => {
    if (names.length === 0) return true;
    if (o === null || typeof o !== 'object') return false;
    const [n, ...rest] = names;
    if (n === '*' || n === '[]' || n === '[-]') return Object.keys(o).some((k) => has(o[k], rest));
    return Object.prototype.hasOwnProperty.call(o, n) && has(o[n], rest);
};
const prune = (o, names) => {
    if (o === null || typeof o !== 'object' || names.length === 0) return false;
    const [n, ...rest] = names;
    if (n === '[-]' && Array.isArray(o)) {
        let pruned = false;
        for (let i = o.length - 1; i >= 0; i--) if (has(o[i], rest)) { o.splice(i, 1); pruned = true; }
        return pruned;
    }
    if (n === '*' || n === '[]') {
        let pruned = false;
        for (const k of Object.keys(o)) {
            if (rest.length === 0) { delete o[k]; pruned = true; } else if (prune(o[k], rest)) pruned = true;
        }
        return pruned;
    }
    if (!Object.prototype.hasOwnProperty.call(o, n)) return false;
    if (rest.length === 0) { delete o[n]; return true; }
    return prune(o[n], rest);
};
const split = (s) => String(s || '').split(/\s+/).filter((p) => p && p !== 'important' && p !== 'legacyImportant');
const pruneJson = (o, paths, needles) => {
    const ps = split(paths).map((p) => p.split('.'));
    const ns = split(needles).map((p) => p.split('.'));
    if (ps.length === 0 || !ns.every((n) => has(o, n))) return false;
    let pruned = false;
    for (const p of ps) if (prune(o, p)) pruned = true;
    if (pruned) note('pruned', paths);
    return pruned;
};
// Rewrites what a script's XMLHttpRequest reads for requests that `matches`
// (by url and method): `edit` takes the text and gives the new text.
const editXhr = (matches, edit) => {
    const open = XMLHttpRequest.prototype.open;
    const texts = new WeakMap();
    XMLHttpRequest.prototype.open = function (method, url, ...rest) {
        // Each open a new request: a reused object forgets the last one's.
        if (matches({ url: String(url), method: String(method || 'GET').toUpperCase() })) texts.set(this, null);
        else texts.delete(this);
        return open.call(this, method, url, ...rest);
    };
    const read = (xhr, raw) => {
        if (!texts.has(xhr) || xhr.readyState !== 4) return raw;
        let t = texts.get(xhr);
        if (t === null) {
            try { t = edit(String(raw)); } catch (e) { note('xhr edit failed', String(e)); t = raw; }
            if (t !== raw) note('xhr edited', String(raw).length, '->', String(t).length);
            texts.set(xhr, t);
        }
        return t;
    };
    for (const prop of ['responseText', 'response']) {
        const d = Object.getOwnPropertyDescriptor(XMLHttpRequest.prototype, prop);
        if (!d || !d.get) continue;
        Object.defineProperty(XMLHttpRequest.prototype, prop, {
            configurable: true,
            enumerable: d.enumerable,
            get() {
                const raw = d.get.call(this);
                if (!texts.has(this) || typeof raw !== 'string' && prop === 'response') {
                    // A parsed JSON response: edited through its text.
                    if (texts.has(this) && this.readyState === 4 && raw !== null && typeof raw === 'object' && this.responseType === 'json') {
                        try { return JSON.parse(read(this, JSON.stringify(raw))); } catch (e) { return raw; }
                    }
                    return raw;
                }
                return read(this, raw);
            },
        });
    }
};
// Rewrites the body of fetch responses that `matches`: `edit` takes the
// text and gives the new text.
const editFetch = (matches, edit) => {
    const fetch = W.fetch;
    W.fetch = function (resource, init) {
        const url = resource instanceof Request ? resource.url : String(resource);
        const method = String((init && init.method) || (resource instanceof Request && resource.method) || 'GET').toUpperCase();
        const p = fetch.apply(this, arguments);
        if (!matches({ url, method })) return p;
        return p.then((response) => response.clone().text().then((text) => {
            let out;
            try { out = edit(text); } catch (e) { note('fetch edit failed', url, String(e)); return response; }
            if (out === text) return response;
            note('fetch edited', url, text.length, '->', out.length);
            const r = new Response(out, { status: response.status, statusText: response.statusText, headers: response.headers });
            for (const k of ['url', 'type', 'redirected']) {
                try { Object.defineProperty(r, k, { value: response[k] }); } catch (e) {}
            }
            return r;
        }).catch(() => response));
    };
};

// A JSON query (uBlock's documented "jsonq"): a path from the value's top,
// then what to do at what it reaches. Steps: `.name`, `..name` (at any
// depth), `.*` (every member), `[?test]` (only the nodes where the test
// holds: `.a.b` or `..a` there, optionally after `!`, alone or with
// `==`, `!=`, `*=`, `^=`, `$=` a JSON value, or `=/re/flags`). After
// the path: nothing (what it reaches is removed), `=<JSON>` (set),
// `+=<JSON object>` (its members merged in) or `=repl({"regex":…,
// "replacement":…})` (a string's text replaced). Returns null for a query
// it cannot read.
const jsonq = (q) => {
    q = String(q || '').trim();
    let i = 0;
    const name = () => { const m = /^[A-Za-z0-9_$-]+/.exec(q.slice(i)); if (!m) return null; i += m[0].length; return m[0]; };
    // A JSON value written in the query, read to its end.
    const value = () => {
        const s = q.slice(i);
        for (let end = s.length; end > 0; end--) {
            try { const v = JSON.parse(s.slice(0, end)); i += end; return { v }; } catch (e) {}
        }
        return null;
    };
    // A relative path inside a test: steps of .name, ..name, .*
    const relPath = () => {
        const steps = [];
        while (q[i] === '.') {
            if (q.startsWith('..', i)) { i += 2; const n = name(); if (n === null) return null; steps.push({ deep: n }); }
            else { i += 1; if (q[i] === '*') { i += 1; steps.push({ all: true }); } else { const n = name(); if (n === null) return null; steps.push({ name: n }); } }
        }
        return steps;
    };
    const test = () => {
        let not = false;
        if (q[i] === '!') { not = true; i += 1; }
        const path = relPath();
        if (path === null || path.length === 0) return null;
        let op = null, want;
        const ops = ['==', '!=', '*=', '^=', '$='];
        const o = ops.find((x) => q.startsWith(x, i));
        if (o) { i += 2; op = o; const v = value(); if (v === null) return null; want = v.v; }
        else if (q[i] === '=' && q[i + 1] === '/') {
            const m = /^=\/((?:\\.|[^/\\])+)\/([a-z]*)/.exec(q.slice(i));
            if (!m) return null;
            i += m[0].length; op = 're';
            try { want = new RegExp(m[1], m[2].replace(/[gy]/g, '')); } catch (e) { return null; }
        }
        if (q[i] !== ']') return null;
        i += 1;
        return { not, path, op, want };
    };
    const steps = [];
    while (i < q.length) {
        if (q.startsWith('[?', i)) { i += 2; const t = test(); if (t === null) return null; steps.push({ test: t }); continue; }
        if (q.startsWith('..', i)) { i += 2; const n = name(); if (n === null) return null; steps.push({ deep: n }); continue; }
        if (q[i] === '.' || (steps.length === 0 && /[A-Za-z_$]/.test(q[i]))) {
            if (q[i] === '.') i += 1;
            if (q[i] === '*') { i += 1; steps.push({ all: true }); continue; }
            const n = name(); if (n === null) return null; steps.push({ name: n }); continue;
        }
        if (q[i] === '*') { i += 1; steps.push({ all: true }); continue; }
        break;
    }
    let act = { remove: true };
    const rest = q.slice(i);
    if (rest.startsWith('+=')) { i += 2; const v = value(); if (v === null || v.v === null || typeof v.v !== 'object') return null; act = { merge: v.v }; }
    else if (rest.startsWith('=repl(')) {
        // Read as written: a regex's backslashes are its own, not JSON's.
        const body = rest.slice(6).replace(/\)\s*$/, '');
        const field = (k) => { const m = new RegExp('"' + k + '"\\s*:\\s*"((?:\\\\"|[^"])*)"').exec(body); return m ? m[1].replace(/\\"/g, '"') : null; };
        const re = field('regex'), rep = field('replacement');
        if (re === null) return null;
        const m = /^\/(.+)\/([dgimsuvy]*)$/s.exec(re);
        let rx;
        try { rx = m ? new RegExp(m[1], m[2]) : new RegExp(re); } catch (e) { return null; }
        act = { repl: rx, with: rep || '' }; i = q.length;
    } else if (rest.startsWith('=')) { i += 1; const v = value(); if (v === null) return null; act = { set: v.v }; }
    else if (rest.trim() !== '') return null;
    return { steps, act };
};
// Where a relative path leads from `v`: the values found.
const reach = (v, path) => {
    let nodes = [v];
    for (const s of path) {
        const next = [];
        for (const n of nodes) {
            if (n === null || typeof n !== 'object') continue;
            if (s.all) next.push(...Object.values(n));
            else if (s.name !== undefined) { if (Object.prototype.hasOwnProperty.call(n, s.name)) next.push(n[s.name]); }
            else if (s.deep !== undefined) deep(n, s.deep, (p, k) => next.push(p[k]));
        }
        nodes = next;
    }
    return nodes;
};
// Every member named `key` at any depth under `o`, as (owner, key).
const deep = (o, key, found, seen = new Set()) => {
    if (o === null || typeof o !== 'object' || seen.has(o)) return;
    seen.add(o);
    for (const k of Object.keys(o)) {
        if (k === key) found(o, k);
        deep(o[k], key, found, seen);
    }
};
const holds = (t, v) => {
    const found = reach(v, t.path);
    const ok = found.some((x) => {
        switch (t.op) {
            case null: return true;
            case '==': return JSON.stringify(x) === JSON.stringify(t.want);
            case '!=': return JSON.stringify(x) !== JSON.stringify(t.want);
            case '*=': return typeof x === 'string' && x.includes(String(t.want));
            case '^=': return typeof x === 'string' && x.startsWith(String(t.want));
            case '$=': return typeof x === 'string' && x.endsWith(String(t.want));
            case 're': return typeof x === 'string' && t.want.test(x);
        }
        return false;
    });
    return t.not ? !ok : ok;
};
// What a query reaches in `root`, as (owner, key) pairs (owner null: the top).
const jsonqFind = (query, root) => {
    let refs = [{ owner: null, key: null, v: root }];
    for (const s of query.steps) {
        const next = [];
        for (const r of refs) {
            const n = r.v;
            if (s.test) { if (holds(s.test, n)) next.push(r); continue; }
            if (n === null || typeof n !== 'object') continue;
            if (s.all) for (const k of Object.keys(n)) next.push({ owner: n, key: k, v: n[k] });
            else if (s.name !== undefined) { if (Object.prototype.hasOwnProperty.call(n, s.name)) next.push({ owner: n, key: s.name, v: n[s.name] }); }
            else if (s.deep !== undefined) deep(n, s.deep, (p, k) => next.push({ owner: p, key: k, v: p[k] }));
        }
        refs = next;
    }
    return refs;
};
// Does what the query says at what it reaches in `root`. Whether it changed anything.
const jsonqApply = (query, root) => {
    const refs = jsonqFind(query, root);
    let changed = false;
    // Removed from the last: an array's later members first.
    for (const r of refs.slice().reverse()) {
        const a = query.act;
        if (a.remove) {
            if (r.owner === null) continue;
            if (Array.isArray(r.owner)) r.owner.splice(Number(r.key), 1); else delete r.owner[r.key];
            changed = true;
        } else if (a.merge) {
            if (r.v !== null && typeof r.v === 'object' && !Array.isArray(r.v)) { Object.assign(r.v, JSON.parse(JSON.stringify(a.merge))); changed = true; }
        } else if (a.repl) {
            if (r.owner !== null && typeof r.v === 'string') { const t = r.v.replace(a.repl, a.with); if (t !== r.v) { r.owner[r.key] = t; changed = true; } }
        } else if (Object.prototype.hasOwnProperty.call(a, 'set')) {
            if (r.owner !== null) { r.owner[r.key] = JSON.parse(JSON.stringify(a.set)); changed = true; }
        }
    }
    return changed;
};

// @scriptlet set-constant
S['set-constant'] = (chain, value) => {
    if (!chain) return;
    const v = constant(value === undefined ? 'undefined' : value);
    onChain(chain, (owner, name) => {
        try {
            Object.defineProperty(owner, name, { configurable: true, enumerable: true, get() { return v; }, set() {} });
        } catch (e) {}
    });
};

// @scriptlet abort-on-property-read
S['abort-on-property-read'] = (chain) => {
    if (!chain) return;
    onChain(chain, (owner, name) => {
        try {
            Object.defineProperty(owner, name, {
                configurable: true,
                get() { throw new ReferenceError(name + ' is not defined'); },
                set() {},
            });
        } catch (e) {}
    });
};

// @scriptlet abort-on-property-write
S['abort-on-property-write'] = (chain) => {
    if (!chain) return;
    onChain(chain, (owner, name) => {
        try {
            Object.defineProperty(owner, name, {
                configurable: true,
                get() { return undefined; },
                set() { throw new ReferenceError(name + ' is not defined'); },
            });
        } catch (e) {}
    });
};

// @scriptlet abort-current-script
S['abort-current-script'] = (chain, needle) => {
    if (!chain) return;
    const matches = pattern(needle || '');
    onChain(chain, (owner, name) => {
        let held = owner[name];
        const check = () => {
            const s = document.currentScript;
            if (s instanceof HTMLScriptElement && matches(s.src || s.textContent)) {
                throw new ReferenceError(name + ' is not defined');
            }
        };
        try {
            Object.defineProperty(owner, name, {
                configurable: true,
                get() { check(); return held; },
                set(v) { check(); held = v; },
            });
        } catch (e) {}
    });
};

// @scriptlet addEventListener-defuser
S['addEventListener-defuser'] = (type, needle) => {
    const t = pattern(type || '', true);
    const n = pattern(needle || '', true);
    const add = EventTarget.prototype.addEventListener;
    EventTarget.prototype.addEventListener = function (kind, handler, ...rest) {
        let text = '';
        try { text = String(typeof handler === 'function' ? handler : handler && handler.handleEvent); } catch (e) {}
        if ((type || needle) && t(kind) && n(text)) return undefined;
        return add.call(this, kind, handler, ...rest);
    };
};

// @scriptlet no-setTimeout-if
S['no-setTimeout-if'] = (needle, delay) => {
    if (!needle && !delay) return;
    const n = pattern(needle || '', true);
    const d = delay ? (delay.startsWith('!') ? (ms) => String(ms) !== delay.slice(1) : (ms) => String(ms) === delay) : () => true;
    const set = W.setTimeout;
    W.setTimeout = function (handler, ms, ...rest) {
        if (n(String(handler)) && d(ms === undefined ? 0 : ms)) return set.call(this, function () {}, ms);
        return set.call(this, handler, ms, ...rest);
    };
};

// @scriptlet no-setInterval-if
S['no-setInterval-if'] = (needle, delay) => {
    if (!needle && !delay) return;
    const n = pattern(needle || '', true);
    const d = delay ? (delay.startsWith('!') ? (ms) => String(ms) !== delay.slice(1) : (ms) => String(ms) === delay) : () => true;
    const set = W.setInterval;
    W.setInterval = function (handler, ms, ...rest) {
        if (n(String(handler)) && d(ms === undefined ? 0 : ms)) return set.call(this, function () {}, ms);
        return set.call(this, handler, ms, ...rest);
    };
};

// @scriptlet no-requestAnimationFrame-if
S['no-requestAnimationFrame-if'] = (needle) => {
    if (!needle) return;
    const n = pattern(needle, true);
    const raf = W.requestAnimationFrame;
    W.requestAnimationFrame = function (handler) {
        if (n(String(handler))) return raf.call(this, function () {});
        return raf.call(this, handler);
    };
};

// @scriptlet no-window-open-if
S['no-window-open-if'] = (needle) => {
    const n = pattern(needle || '', true);
    const open = W.open;
    W.open = function (url, ...rest) {
        if (n(url === undefined ? '' : String(url))) {
            // A window that is never shown, enough for a page that closes it.
            return { closed: false, close() { this.closed = true; }, focus() {}, blur() {}, postMessage() {}, document: document.implementation.createHTMLDocument(''), location: { href: '' } };
        }
        return open.call(this, url, ...rest);
    };
};

// @scriptlet no-fetch-if
S['no-fetch-if'] = (props) => {
    if (props === undefined) return;
    const fetch = W.fetch;
    W.fetch = function (resource, init) {
        const details = {
            url: resource instanceof Request ? resource.url : String(resource),
            method: String((init && init.method) || (resource instanceof Request && resource.method) || 'GET').toUpperCase(),
        };
        if (props !== '' && propsMatch(props, details)) {
            return Promise.resolve(new Response('', { status: 200, statusText: 'OK' }));
        }
        return fetch.apply(this, arguments);
    };
};

// @scriptlet no-xhr-if
S['no-xhr-if'] = (props) => {
    if (!props) return;
    const open = XMLHttpRequest.prototype.open;
    const send = XMLHttpRequest.prototype.send;
    const stopped = new WeakSet();
    XMLHttpRequest.prototype.open = function (method, url, ...rest) {
        // Each open a new request: a reused object stopped before is a real
        // one again unless this request matches too.
        if (stopped.has(this)) {
            stopped.delete(this);
            for (const k of ['readyState', 'status', 'statusText', 'responseText', 'response']) delete this[k];
        }
        if (propsMatch(props, { url: String(url), method: String(method || 'GET').toUpperCase() })) stopped.add(this);
        return open.call(this, method, url, ...rest);
    };
    XMLHttpRequest.prototype.send = function () {
        if (!stopped.has(this)) return send.apply(this, arguments);
        // Answered at once, empty, as if the server had said nothing.
        for (const [k, v] of [['readyState', 4], ['status', 200], ['statusText', 'OK'], ['responseText', ''], ['response', '']]) {
            try { Object.defineProperty(this, k, { value: v, configurable: true }); } catch (e) {}
        }
        setTimeout(() => {
            for (const e of ['readystatechange', 'load', 'loadend']) this.dispatchEvent(new Event(e));
        }, 1);
    };
};

// @scriptlet json-prune
S['json-prune'] = (paths, needles) => {
    if (paths === undefined) return;
    const parse = JSON.parse;
    JSON.parse = function () {
        const o = parse.apply(this, arguments);
        try { pruneJson(o, paths, needles); } catch (e) {}
        return o;
    };
    const json = Response.prototype.json;
    Response.prototype.json = function () {
        return json.apply(this, arguments).then((o) => { try { pruneJson(o, paths, needles); } catch (e) {} return o; });
    };
};

// @scriptlet json-prune-fetch-response
S['json-prune-fetch-response'] = (paths, needles, ...rest) => {
    if (!paths) return;
    const props = extra(rest).propsToMatch || '';
    editFetch((d) => propsMatch(props, d), (text) => {
        const o = JSON.parse(text);
        return pruneJson(o, paths, needles) ? JSON.stringify(o) : text;
    });
};

// @scriptlet json-prune-xhr-response
S['json-prune-xhr-response'] = (paths, needles, ...rest) => {
    if (!paths) return;
    const props = extra(rest).propsToMatch || '';
    editXhr((d) => propsMatch(props, d), (text) => {
        const o = JSON.parse(text);
        return pruneJson(o, paths, needles) ? JSON.stringify(o) : text;
    });
};

// @scriptlet trusted-replace-fetch-response
S['trusted-replace-fetch-response'] = (find, replacement, props) => {
    if (!find) return;
    const re = replacer(find);
    if (re === null) return;
    editFetch((d) => propsMatch(props || '', d), (text) => text.replace(re, replacement || ''));
};

// @scriptlet trusted-replace-xhr-response
S['trusted-replace-xhr-response'] = (find, replacement, props) => {
    if (!find) return;
    const re = replacer(find);
    if (re === null) return;
    editXhr((d) => propsMatch(props || '', d), (text) => text.replace(re, replacement || ''));
};

// @scriptlet trusted-prevent-dom-bypass
// A page that takes a fresh copy of `prop` (fetch, Request) from a frame it
// adds, to get past what the scriptlets changed, is given this window's.
S['trusted-prevent-dom-bypass'] = (method, prop) => {
    if (!method) return;
    const names = method.split('.');
    const last = names.pop();
    let owner = W;
    for (const n of names) { owner = owner && owner[n]; }
    if (!owner || typeof owner[last] !== 'function') return;
    const original = owner[last];
    const fix = (node) => {
        try {
            const frames = node instanceof HTMLIFrameElement ? [node] : node && node.querySelectorAll ? node.querySelectorAll('iframe') : [];
            for (const f of frames) {
                const w = f.contentWindow;
                if (!w) continue;
                if (prop) { try { w[prop] = W[prop]; } catch (e) {} } else {
                    for (const k of ['fetch', 'Request', 'XMLHttpRequest', 'JSON', 'setTimeout', 'setInterval']) { try { w[k] = W[k]; } catch (e) {} }
                }
            }
        } catch (e) {}
    };
    owner[last] = function (...args) {
        const r = original.apply(this, args);
        for (const a of args) fix(a);
        return r;
    };
};

// @scriptlet remove-node-text
S['remove-node-text'] = (nodeName, find) => {
    if (!nodeName) return;
    const name = pattern(nodeName.toLowerCase());
    const text = pattern(find || '');
    const scrub = (node) => {
        if (node.nodeType === 1 && name(node.nodeName.toLowerCase()) && text(node.textContent)) node.textContent = '';
        else if (node.nodeType === 3 && node.parentNode && name('#text') && text(node.textContent)) node.textContent = '';
    };
    new MutationObserver((records) => {
        for (const r of records) for (const n of r.addedNodes) scrub(n);
    }).observe(document, { childList: true, subtree: true });
};

// @scriptlet trusted-replace-node-text
// A page that requires Trusted Types for scripts takes a script's new text
// only through a policy: one of ours, made the first time it is needed.
let scriptPolicy;
const trustedScript = (s) => {
    if (typeof W.trustedTypes === 'undefined' || !W.trustedTypes.createPolicy) return s;
    if (scriptPolicy === undefined) {
        try { scriptPolicy = W.trustedTypes.createPolicy('vergence-scriptlets', { createScript: (t) => t }); } catch (e) { scriptPolicy = null; }
    }
    return scriptPolicy ? scriptPolicy.createScript(s) : s;
};
// The text of nodes named `nodeName` (a script, say) as they are added,
// before they run: `find` replaced by `replacement`. After them, pairs:
// `condition` (only nodes whose text matches), `excludes` (never nodes
// whose text matches: one already rewritten), `sedCount` (how many
// replacements at most, then it stops).
S['trusted-replace-node-text'] = (nodeName, find, replacement, ...rest) => {
    if (!nodeName || !find) return;
    const name = pattern(nodeName.toLowerCase());
    const re = replacer(find);
    if (re === null) return;
    const x = extra(rest);
    const when = pattern(x.condition || '');
    const unless = x.excludes ? pattern(x.excludes) : () => false;
    let left = x.sedCount ? Number(x.sedCount) || 0 : Infinity;
    const observer = new MutationObserver((records) => {
        for (const r of records) for (const added of r.addedNodes) {
            if (left <= 0) { observer.disconnect(); return; }
            // A script the parser adds can be seen before its text arrives:
            // its text then comes as a text node of its own, before it runs.
            const n = added.nodeType === 3 ? added.parentNode : added;
            if (!n || n.nodeType !== 1 || !name(n.nodeName.toLowerCase())) continue;
            const text = n.textContent;
            if (!text || !when(text) || unless(text)) continue;
            re.lastIndex = 0;
            const out = text.replace(re, replacement === undefined ? '' : replacement);
            if (out === text) continue;
            try { n.textContent = trustedScript(out); left -= 1; note('node text replaced', nodeName); } catch (e) { note('node text not replaced', String(e)); }
        }
    });
    observer.observe(document, { childList: true, subtree: true });
};

// @scriptlet trusted-edit-inbound-object
// What a call (`propChain`, as JSON.stringify) is given at `argPos` edited
// by the query `jsonq` first: a copy, so the page's own object is left as
// it was.
S['trusted-edit-inbound-object'] = (propChain, argPos, query) => {
    if (!propChain || query === undefined) return;
    const q = jsonq(query);
    if (q === null) { note('query not read', query); return; }
    const at = Number(argPos) || 0;
    const stringify = JSON.stringify;
    const parse = JSON.parse;
    onChain(propChain, (owner, prop) => {
        const original = owner[prop];
        if (typeof original !== 'function') return;
        owner[prop] = function (...args) {
            const a = args[at];
            try {
                if (a !== null && typeof a === 'object' && jsonqFind(q, a).length > 0) {
                    const copy = parse(stringify(a));
                    if (jsonqApply(q, copy)) { args[at] = copy; note('inbound object edited', propChain); }
                }
            } catch (e) {}
            return original.apply(this, args);
        };
    });
};

// @scriptlet json-edit-fetch-response
// JSON fetched from addresses that match `propsToMatch`: what the query
// reaches removed (a list not trusted may only remove).
S['json-edit-fetch-response'] = (query, ...rest) => {
    const q = jsonq(query);
    if (q === null || !q.act.remove) return;
    const props = extra(rest).propsToMatch || '';
    editFetch((d) => propsMatch(props, d), (text) => {
        const o = JSON.parse(text);
        return jsonqApply(q, o) ? JSON.stringify(o) : text;
    });
};

// @scriptlet set-local-storage-item
S['set-local-storage-item'] = (key, value) => {
    if (!key) return;
    try {
        if (value === '$remove$') { W.localStorage.removeItem(key); return; }
        const allowed = { undefined: 'undefined', false: 'false', true: 'true', null: 'null', emptyArr: '[]', emptyObj: '{}', '': '', "''": '', yes: 'yes', no: 'no', on: 'on', off: 'off' };
        let v;
        if (Object.prototype.hasOwnProperty.call(allowed, value)) v = allowed[value];
        else if (/^\d+$/.test(value) && Number(value) <= 0x7FFF) v = value;
        else return;
        W.localStorage.setItem(key, v);
    } catch (e) {}
};

// @scriptlet remove-cookie
S['remove-cookie'] = (needle) => {
    const n = pattern(needle || '');
    const host = location.hostname;
    const remove = () => {
        for (const c of document.cookie.split(';')) {
            const name = c.split('=')[0].trim();
            if (!name || !n(name)) continue;
            const gone = name + '=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/';
            document.cookie = gone;
            const parts = host.split('.');
            for (let i = 0; i < parts.length - 1; i++) document.cookie = gone + '; domain=.' + parts.slice(i).join('.');
        }
    };
    remove();
    W.addEventListener('beforeunload', remove);
    document.addEventListener('visibilitychange', remove);
};

// @scriptlet href-sanitizer
S['href-sanitizer'] = (selector, source) => {
    if (!selector) return;
    const from = source || 'text';
    const clean = () => {
        for (const a of document.querySelectorAll(selector)) {
            let url = '';
            if (from === 'text') url = a.textContent.trim();
            else if (from.startsWith('[') && from.endsWith(']')) url = a.getAttribute(from.slice(1, -1)) || '';
            else if (from.startsWith('?')) { try { url = new URL(a.href).searchParams.get(from.slice(1)) || ''; } catch (e) {} }
            if (/^https?:\/\//.test(url)) { try { a.href = new URL(url).href; } catch (e) {} }
        }
    };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', clean, { once: true }); else clean();
};

// @scriptlet nano-setTimeout-booster
S['nano-setTimeout-booster'] = (needle, delay, boost) => {
    const n = pattern(needle || '');
    const ms = delay === undefined || delay === '' ? 1000 : delay === '*' ? null : Number(delay);
    let b = boost === undefined || boost === '' ? 0.05 : Number(boost);
    if (!(b >= 0.001 && b <= 50)) b = 0.05;
    const set = W.setTimeout;
    W.setTimeout = function (handler, wait, ...rest) {
        if (n(String(handler)) && (ms === null || Number(wait) === ms)) wait = Number(wait) * b;
        return set.call(this, handler, wait, ...rest);
    };
};

// @scriptlet nano-setInterval-booster
S['nano-setInterval-booster'] = (needle, delay, boost) => {
    const n = pattern(needle || '');
    const ms = delay === undefined || delay === '' ? 1000 : delay === '*' ? null : Number(delay);
    let b = boost === undefined || boost === '' ? 0.05 : Number(boost);
    if (!(b >= 0.001 && b <= 50)) b = 0.05;
    const set = W.setInterval;
    W.setInterval = function (handler, wait, ...rest) {
        if (n(String(handler)) && (ms === null || Number(wait) === ms)) wait = Number(wait) * b;
        return set.call(this, handler, wait, ...rest);
    };
};

// @scriptlet nowebrtc
S['nowebrtc'] = () => {
    const stub = function () { throw new DOMException('WebRTC is turned off on this site', 'NotAllowedError'); };
    for (const k of ['RTCPeerConnection', 'webkitRTCPeerConnection']) {
        if (k in W) { try { W[k] = stub; } catch (e) {} }
    }
};

// @scriptlet noeval
S['noeval'] = () => {
    W.eval = new Proxy(W.eval, { apply() { return undefined; } });
};

// @scriptlet remove-attr
S['remove-attr'] = (attrs, selector, behavior) => {
    if (!attrs) return;
    const names = attrs.split(/\s*\|\s*/).filter(Boolean);
    const sel = selector || names.map((a) => '[' + CSS.escape(a) + ']').join(',');
    const strip = () => {
        try { for (const el of document.querySelectorAll(sel)) for (const a of names) el.removeAttribute(a); } catch (e) {}
    };
    const watch = () => { strip(); if (behavior && behavior.includes('stay')) new MutationObserver(strip).observe(document.documentElement, { attributes: true, childList: true, subtree: true }); };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', watch, { once: true }); else watch();
};

// @scriptlet remove-class
S['remove-class'] = (classes, selector, behavior) => {
    if (!classes) return;
    const names = classes.split(/\s*\|\s*/).filter(Boolean);
    const sel = selector || names.map((c) => '.' + CSS.escape(c)).join(',');
    const strip = () => {
        try { for (const el of document.querySelectorAll(sel)) el.classList.remove(...names); } catch (e) {}
    };
    const watch = () => { strip(); if (behavior && behavior.includes('stay')) new MutationObserver(strip).observe(document.documentElement, { attributes: true, childList: true, subtree: true }); };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', watch, { once: true }); else watch();
};
