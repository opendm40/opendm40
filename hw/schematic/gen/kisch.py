"""Small KiCad schematic writer.

Places symbols from the stock KiCad libraries (or custom ones built in
Python), draws orthogonal wires, adds junctions where three or more
connection points meet, labels, power symbols, notes and frames, and
writes .kicad_sch files for a flat multi-sheet project.

It also keeps its own netlist (union-find over pins, wire segments and
labels) so the result can be compared with what kicad-cli exports.
"""

import math
import re
import uuid as _uuid

LIBDIR = "/usr/share/kicad/symbols"
FILE_VERSION = "20260306"
SYMLIB_VERSION = "20251024"
GRID = 1.27

# --------------------------------------------------------------------------
# s-expressions


_N = [0]


def _uid():
    """Repeatable UUIDs, so that a regenerated file differs only where the drawing does."""
    _N[0] += 1
    return _uuid.uuid5(_uuid.NAMESPACE_URL, f"opendm40/dm40-dmm/{_N[0]}")


class Sym(str):
    """Bare atom (not quoted on output)."""


def tokenize(s):
    i, n = 0, len(s)
    while i < n:
        c = s[i]
        if c in " \t\r\n":
            i += 1
        elif c in "()":
            yield c
            i += 1
        elif c == '"':
            j = i + 1
            buf = []
            while s[j] != '"':
                if s[j] == "\\":
                    buf.append(s[j + 1])
                    j += 2
                else:
                    buf.append(s[j])
                    j += 1
            yield ("str", "".join(buf))
            i = j + 1
        else:
            j = i
            while j < n and s[j] not in ' \t\r\n()"':
                j += 1
            yield Sym(s[i:j])
            i = j


def parse(s):
    stack = [[]]
    for t in tokenize(s):
        if t == "(":
            stack.append([])
        elif t == ")":
            x = stack.pop()
            stack[-1].append(x)
        elif isinstance(t, tuple):
            stack[-1].append(t[1])
        else:
            stack[-1].append(t)
    return stack[0][0]


def q(s):
    s = str(s).replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")
    return '"' + s + '"'


def dump(x, ind=0):
    if isinstance(x, list):
        if not x:
            return "()"
        simple = all(not isinstance(e, list) for e in x)
        if simple:
            return "(" + " ".join(dump(e) for e in x) + ")"
        out = "(" + " ".join(dump(e) for e in x if not isinstance(e, list))
        for e in x:
            if isinstance(e, list):
                out += "\n" + "\t" * (ind + 1) + dump(e, ind + 1)
        return out + "\n" + "\t" * ind + ")"
    if isinstance(x, Sym):
        return str(x)
    if isinstance(x, bool):
        return "yes" if x else "no"
    if isinstance(x, (int, float)):
        return fmt(x)
    return q(x)


def fmt(v):
    v = round(float(v), 4)
    if v == int(v):
        return str(int(v))
    return ("%.4f" % v).rstrip("0").rstrip(".")


def find(node, key):
    for e in node:
        if isinstance(e, list) and e and e[0] == key:
            return e
    return None


def findall(node, key):
    return [e for e in node if isinstance(e, list) and e and e[0] == key]


# --------------------------------------------------------------------------
# library symbols

_libcache = {}


def load_lib(lib):
    if lib not in _libcache:
        tree = parse(open(f"{LIBDIR}/{lib}.kicad_sym").read())
        _libcache[lib] = {e[1]: e for e in findall(tree, "symbol")}
    return _libcache[lib]


def lib_symbol(lib_id):
    lib, name = lib_id.split(":")
    syms = load_lib(lib)
    node = [list(e) if isinstance(e, list) else e for e in syms[name]]
    ext = find(node, "extends")
    if ext:
        parent = lib_symbol(f"{lib}:{ext[1]}")
        pnode = [e for e in parent.node if not (isinstance(e, list) and e[0] in ("property", "symbol"))]
        props = findall(node, "property")
        subs = [ren_sub(e, ext[1], name) for e in findall(parent.node, "symbol")]
        newnode = [Sym("symbol"), lib_id] + [e for e in pnode[2:]] + props + subs
        node = newnode
    else:
        node[1] = lib_id
    return LibSym(lib_id, node)


def ren_sub(sub, old, new):
    sub = list(sub)
    sub[1] = sub[1].replace(old + "_", new + "_", 1)
    return sub


class LibSym:
    def __init__(self, lib_id, node):
        self.lib_id = lib_id
        self.node = node
        self.pins = {}  # number -> (unit, x, y, angle, name, length)
        for sub in findall(node, "symbol"):
            m = re.match(r".*_(\d+)_(\d+)$", sub[1])
            unit = int(m.group(1)) if m else 0
            style = int(m.group(2)) if m else 1
            if style == 2:
                continue
            for p in findall(sub, "pin"):
                at = find(p, "at")
                num = find(p, "number")[1]
                name = find(p, "name")[1]
                ln = find(p, "length")
                self.pins.setdefault(num, []).append(
                    (unit, float(at[1]), float(at[2]), float(at[3]) if len(at) > 3 else 0,
                     name, float(ln[1]) if ln else 0))
        self.units = sorted({u for v in self.pins.values() for (u, *_r) in v} - {0}) or [1]
        # graphic bounding box per unit (lib coords), for overlap checks
        self.bbox = {}
        for sub in findall(node, "symbol"):
            m = re.match(r".*_(\d+)_(\d+)$", sub[1])
            unit = int(m.group(1)) if m else 0
            pts = []
            for g in sub[2:]:
                if not isinstance(g, list):
                    continue
                if g[0] == "rectangle":
                    s, e = find(g, "start"), find(g, "end")
                    pts += [(float(s[1]), float(s[2])), (float(e[1]), float(e[2]))]
                elif g[0] in ("polyline", "bezier"):
                    for xy in findall(find(g, "pts"), "xy"):
                        pts.append((float(xy[1]), float(xy[2])))
                elif g[0] == "circle":
                    c, r = find(g, "center"), float(find(g, "radius")[1])
                    pts += [(float(c[1]) - r, float(c[2]) - r), (float(c[1]) + r, float(c[2]) + r)]
                elif g[0] == "arc":
                    for k in ("start", "mid", "end"):
                        a = find(g, k)
                        pts.append((float(a[1]), float(a[2])))
                elif g[0] == "pin":
                    at = find(g, "at")
                    pts.append((float(at[1]), float(at[2])))
            if pts:
                self.bbox.setdefault(unit, []).extend(pts)

    def pin_list(self, unit):
        out = {}
        for num, lst in self.pins.items():
            for (u, x, y, a, name, ln) in lst:
                if u in (0, unit):
                    out[num] = (x, y, a, name, ln)
        return out

    def body_pts(self, unit):
        return self.bbox.get(0, []) + self.bbox.get(unit, [])


def custom_symbol(lib_id, ref, value, body, pins, *, pin_names_offset=1.016,
                  hide_pin_numbers=False, hide_pin_names=False, desc="", ref_at=None, val_at=None,
                  units=None, power=False):
    """Build a symbol.

    body: list of graphic items in lib coords, each a ready s-expression list.
    pins: list of dicts {num, name, x, y, angle, length, type, unit}
    units: if given, number of units (pins carry 'unit').
    """
    name = lib_id.split(":")[1]
    node = [Sym("symbol"), lib_id]
    if hide_pin_numbers:
        node.append([Sym("pin_numbers"), [Sym("hide"), Sym("yes")]])
    pn = [Sym("pin_names"), [Sym("offset"), pin_names_offset]]
    if hide_pin_names:
        pn.append([Sym("hide"), Sym("yes")])
    node.append(pn)
    if power:
        node.append([Sym("power")])
    node += [[Sym("exclude_from_sim"), Sym("no")], [Sym("in_bom"), Sym("no" if power else "yes")],
             [Sym("on_board"), Sym("no" if power else "yes")]]
    ra = ref_at or (0, 2.54, 0)
    va = val_at or (0, -2.54, 0)
    node.append(prop("Reference", ref, ra[0], ra[1], ra[2], hide=power, justify=ra[3] if len(ra) > 3 else None))
    node.append(prop("Value", value, va[0], va[1], va[2], justify=va[3] if len(va) > 3 else None))
    node.append(prop("Footprint", "", 0, 0, 0, hide=True))
    node.append(prop("Datasheet", "", 0, 0, 0, hide=True))
    node.append(prop("Description", desc, 0, 0, 0, hide=True))
    nunits = units or 1
    per_unit = isinstance(body, dict)
    if not per_unit:
        node.append([Sym("symbol"), f"{name}_0_1"] + body)
    for u in range(1, nunits + 1):
        sub = [Sym("symbol"), f"{name}_{u}_1"] + (body.get(u, []) if per_unit else [])
        for p in pins:
            if p.get("unit", 1) != u:
                continue
            pe = [Sym("pin"), Sym(p.get("type", "passive")), Sym(p.get("shape", "line")),
                  [Sym("at"), p["x"], p["y"], p["angle"]], [Sym("length"), p.get("length", 2.54)]]
            if p.get("hide"):
                pe.append([Sym("hide"), Sym("yes")])
            pe += [[Sym("name"), p.get("name", "~"), font_eff(p.get("nsize", 1.27))],
                   [Sym("number"), str(p["num"]), font_eff(p.get("nsize", 1.27))]]
            sub.append(pe)
        node.append(sub)
    return LibSym(lib_id, node)


def font_eff(size=1.27, justify=None, hide=False, bold=False, italic=False):
    f = [Sym("font"), [Sym("size"), size, size]]
    if bold:
        f.append([Sym("bold"), Sym("yes")])
    if italic:
        f.append([Sym("italic"), Sym("yes")])
    e = [Sym("effects"), f]
    if justify:
        e.append([Sym("justify")] + [Sym(j) for j in justify.split()])
    if hide:
        e.append([Sym("hide"), Sym("yes")])
    return e


def prop(name, value, x, y, a=0, hide=False, size=1.27, justify=None):
    p = [Sym("property"), name, value, [Sym("at"), x, y, a]]
    if hide:
        p.append([Sym("hide"), Sym("yes")])
    p.append(font_eff(size, justify))
    return p


# graphic helpers (lib coords, y up)
def g_rect(x0, y0, x1, y1, width=0.254, fill="background"):
    return [Sym("rectangle"), [Sym("start"), x0, y0], [Sym("end"), x1, y1],
            [Sym("stroke"), [Sym("width"), width], [Sym("type"), Sym("default")]],
            [Sym("fill"), [Sym("type"), Sym(fill)]]]


def g_poly(pts, width=0.254, fill="none"):
    return [Sym("polyline"), [Sym("pts")] + [[Sym("xy"), x, y] for x, y in pts],
            [Sym("stroke"), [Sym("width"), width], [Sym("type"), Sym("default")]],
            [Sym("fill"), [Sym("type"), Sym(fill)]]]


def g_circle(x, y, r, width=0.254, fill="none"):
    return [Sym("circle"), [Sym("center"), x, y], [Sym("radius"), r],
            [Sym("stroke"), [Sym("width"), width], [Sym("type"), Sym("default")]],
            [Sym("fill"), [Sym("type"), Sym(fill)]]]


def g_arc(s, m, e, width=0.254):
    return [Sym("arc"), [Sym("start"), *s], [Sym("mid"), *m], [Sym("end"), *e],
            [Sym("stroke"), [Sym("width"), width], [Sym("type"), Sym("default")]],
            [Sym("fill"), [Sym("type"), Sym("none")]]]


def g_text(t, x, y, size=1.27, a=0):
    return [Sym("text"), t, [Sym("at"), x, y, a], font_eff(size)]


# --------------------------------------------------------------------------
# geometry


def snap(v):
    return round(round(v / GRID) * GRID, 4)


def P(x, y):
    return (round(x, 3), round(y, 3))


def xform(px, py, ang, mirror):
    """Lib coords (y up) -> offset in sheet coords (y down)."""
    x, y = px, -py
    # mirror in lib space applied before rotation (KiCad applies orientation
    # matrix = rotation then mirror; we verify against kicad-cli netlists)
    a = ang % 360
    # rotation: sheet y is down; KiCad rotates counterclockwise on screen
    for _ in range(int(a // 90)):
        x, y = y, -x
    if mirror == "x":
        y = -y
    elif mirror == "y":
        x = -x
    return x, y


# --------------------------------------------------------------------------
# schematic objects


class Placed:
    def __init__(self, sheet, lib, ref, value, x, y, rot=0, mirror=None, unit=1,
                 fields=None, footprint="", props=None, dnp=False, ref_pos=None, val_pos=None,
                 in_bom=True):
        self.sheet, self.lib, self.ref, self.value = sheet, lib, ref, value
        self.x, self.y, self.rot, self.mirror, self.unit = x, y, rot, mirror, unit
        self.footprint = footprint
        self.props = props or {}
        self.dnp = dnp
        self.ref_pos = ref_pos
        self.val_pos = val_pos
        self.in_bom = in_bom
        self.uuid = str(_uid())
        self.pins = {}
        for num, (px, py, pa, name, ln) in lib.pin_list(unit).items():
            dx, dy = xform(px, py, rot, mirror)
            self.pins[num] = P(x + dx, y + dy)
        self.names = {}
        for num, (px, py, pa, name, ln) in lib.pin_list(unit).items():
            self.names.setdefault(name, []).append(num)

    def __getitem__(self, k):
        """Pin position by number or (unique) name."""
        k = str(k)
        if k in self.pins:
            return self.pins[k]
        lst = self.names.get(k)
        if lst and len(lst) == 1:
            return self.pins[lst[0]]
        raise KeyError(f"{self.ref}: no pin {k!r} (have {sorted(self.pins)})")

    def bbox(self):
        pts = [xform(px, py, self.rot, self.mirror) for px, py in self.lib.body_pts(self.unit)]
        if not pts:
            return None
        xs = [self.x + p[0] for p in pts]
        ys = [self.y + p[1] for p in pts]
        return min(xs), min(ys), max(xs), max(ys)


class Sheet:
    def __init__(self, project, name, filename, title, paper="A3", page=1):
        self.project, self.name, self.filename = project, name, filename
        self.title, self.paper, self.page = title, paper, page
        self.uuid = str(_uid())
        self.parts = []
        self.wires = []      # (p, q)
        self.soft = set()    # wires drawn dashed (inferred connection)
        self.inferred = False
        self.labels = []     # (kind, text, (x,y), angle, shape)
        self.powers = []     # Placed power symbols
        self.notes = []      # raw s-exprs (text, rectangles)
        self.noconn = []
        self.extra_junctions = []
        self.sheet_syms = []  # child sheets (root only)
        self.texts = []

    # ---- parts
    def add(self, lib_id, ref, value, x, y, rot=0, mirror=None, unit=1, **kw):
        lib = self.project.libsym(lib_id)
        p = Placed(self, lib, ref, value, snap(x), snap(y), rot, mirror, unit, **kw)
        self.parts.append(p)
        self.project.register(p)
        return p

    def power(self, kind, x, y, rot=0, value=None):
        lib = self.project.libsym(f"power:{kind}")
        self.project.pwr_n += 1
        p = Placed(self, lib, f"#PWR{self.project.pwr_n:03d}", value or kind, snap(x), snap(y), rot)
        self.powers.append(p)
        return p

    # ---- wires
    def wire(self, *pts):
        pts = [P(*p) for p in pts]
        for a, b in zip(pts, pts[1:]):
            if a == b:
                continue
            if a[0] != b[0] and a[1] != b[1]:
                raise ValueError(f"{self.name}: diagonal wire {a} -> {b}")
            self.wires.append((a, b))
            if self.inferred:
                self.soft.add((a, b))

    def hv(self, a, b):
        """Wire a -> b: horizontal first, then vertical."""
        self.wire(a, (b[0], a[1]), b)

    def vh(self, a, b):
        self.wire(a, (a[0], b[1]), b)

    def label(self, text, at, angle=0, kind="label", shape="passive"):
        self.labels.append((kind, text, P(*at), angle, shape))

    def glabel(self, text, at, angle=0, shape="bidirectional"):
        self.label(text, at, angle, "global_label", shape)

    def nc(self, at):
        self.noconn.append(P(*at))

    def junction(self, at):
        self.extra_junctions.append(P(*at))

    def text(self, t, x, y, size=1.27, justify="left", bold=False, italic=False, angle=0):
        self.texts.append((t, x, y, size, bold))
        self.notes.append([Sym("text"), t, [Sym("exclude_from_sim"), Sym("no")],
                           [Sym("at"), x, y, angle], font_eff(size, justify + " top", bold=bold, italic=italic),
                           [Sym("uuid"), str(_uid())]])

    def frame(self, x0, y0, x1, y1, title=None, dash=True, color=None):
        st = [Sym("stroke"), [Sym("width"), 0.1524], [Sym("type"), Sym("dash" if dash else "default")]]
        if color:
            st.append([Sym("color")] + list(color))
        self.notes.append([Sym("rectangle"), [Sym("start"), x0, y0], [Sym("end"), x1, y1], st,
                           [Sym("fill"), [Sym("type"), Sym("none")]], [Sym("uuid"), str(_uid())]])
        if title:
            self.text(title, x0 + 1.27, y0 + 2.54, size=1.778, bold=True)

    def line(self, pts, dash=False, width=0.1524):
        self.notes.append([Sym("polyline"), [Sym("pts")] + [[Sym("xy"), x, y] for x, y in pts],
                           [Sym("stroke"), [Sym("width"), width], [Sym("type"), Sym("dash" if dash else "default")]],
                           [Sym("uuid"), str(_uid())]])

    # ---- connectivity
    def conn_points(self):
        pts = []
        for p in self.parts + self.powers:
            pts += list(p.pins.values())
        return pts

    def split_wires(self):
        """Split wires at every connection point lying on them (KiCad does the
        same when it sees a junction or a pin on a wire end)."""
        pts = set(self.conn_points())
        for a, b in self.wires:
            pts.add(a)
            pts.add(b)
        for (_k, _t, at, _a, _s) in self.labels:
            pts.add(at)
        out = []
        for a, b in self.wires:
            inner = [p for p in pts if on_seg(p, a, b) and p not in (a, b)]
            seq = sorted([a, b] + inner, key=lambda p: (p[0] - a[0]) ** 2 + (p[1] - a[1]) ** 2)
            out += list(zip(seq, seq[1:]))
        return out

    def junctions(self):
        cnt = {}
        for a, b in self.wires:
            for p in (a, b):
                cnt[p] = cnt.get(p, 0) + 1
        # T: wire end landing in another wire's interior
        js = set()
        for a, b in self.wires:
            for p in list(cnt):
                if on_seg(p, a, b) and p not in (a, b):
                    js.add(p)
        pinpts = {}
        for part in self.parts + self.powers:   # stacked pins of one part count once
            for p in set(part.pins.values()):
                pinpts[p] = pinpts.get(p, 0) + 1
        for p, c in cnt.items():
            if c + pinpts.get(p, 0) >= 3:
                js.add(p)
        # a pin in the middle of a wire
        for p in pinpts:
            for a, b in self.wires:
                if on_seg(p, a, b) and p not in (a, b):
                    js.add(p)
        return sorted(js | set(self.extra_junctions))


def on_seg(p, a, b):
    if a[0] == b[0] == p[0]:
        return min(a[1], b[1]) <= p[1] <= max(a[1], b[1])
    if a[1] == b[1] == p[1]:
        return min(a[0], b[0]) <= p[0] <= max(a[0], b[0])
    return False


class Project:
    def __init__(self, name):
        self.name = name
        self.libs = {}
        self.custom = {}
        self.sheets = []
        self.refs = {}
        self.pwr_n = 0
        self.root_uuid = str(_uid())

    def libsym(self, lib_id):
        if lib_id in self.custom:
            return self.custom[lib_id]
        if lib_id not in self.libs:
            self.libs[lib_id] = lib_symbol(lib_id)
        return self.libs[lib_id]

    def define(self, ls):
        self.custom[ls.lib_id] = ls
        return ls

    def register(self, p):
        key = (p.ref, p.unit)
        if key in self.refs:
            raise ValueError(f"duplicate {p.ref} unit {p.unit}")
        self.refs[key] = p

    def sheet(self, name, title, paper="A3"):
        s = Sheet(self, name, f"{name}.kicad_sch", title, paper, page=len(self.sheets) + 2)
        self.sheets.append(s)
        return s

    # ---- netlist of our own
    def netlist(self):
        parent = {}

        def f(x):
            parent.setdefault(x, x)
            while parent[x] != x:
                parent[x] = parent[parent[x]]
                x = parent[x]
            return x

        def u(a, b):
            parent[f(a)] = f(b)

        for s in self.sheets:
            for a, b in s.split_wires():
                u((s.name, a), (s.name, b))
            for p in s.parts:
                for num, at in p.pins.items():
                    u(("pin", p.ref, num), (s.name, at))
            for p in s.powers:
                for num, at in p.pins.items():
                    # PWR_FLAG only marks a net as driven; it does not name it
                    key = ("flag", p.ref) if p.value == "PWR_FLAG" else ("net", p.value)
                    u(key, (s.name, at))
            for (kind, text, at, _a, _sh) in s.labels:
                key = ("net", text) if kind == "global_label" else ("lnet", s.name, text)
                u(key, (s.name, at))
        nets = {}
        for k in list(parent):
            if k[0] == "pin":
                nets.setdefault(f(k), []).append((k[1], k[2]))
        return [sorted(v) for v in nets.values()]

    # ---- output
    def write(self, outdir, title, company="", rev="", date="", comments=()):
        import os
        os.makedirs(outdir, exist_ok=True)
        for s in self.sheets:
            with open(f"{outdir}/{s.filename}", "w") as fh:
                fh.write(self.sheet_text(s, title, company, rev, date, comments))
        with open(f"{outdir}/{self.name}.kicad_sch", "w") as fh:
            fh.write(self.root_text(title, company, rev, date, comments))
        with open(f"{outdir}/{self.name}.kicad_pro", "w") as fh:
            fh.write(PRO_TEMPLATE.replace("@NAME@", self.name))
        self.write_libs(outdir)

    def write_libs(self, outdir):
        """Custom symbols as project libraries plus a project sym-lib-table."""
        import copy
        libs = {}
        for lib_id, ls in self.custom.items():
            lib, name = lib_id.split(":", 1)
            node = copy.deepcopy(ls.node)
            node[1] = name
            libs.setdefault(lib, []).append(node)
        rows = []
        for lib, nodes in sorted(libs.items()):
            body = [Sym("kicad_symbol_lib"), [Sym("version"), Sym(SYMLIB_VERSION)], [Sym("generator"), "kisch"],
                    [Sym("generator_version"), "10.0"]] + sorted(nodes, key=lambda n: n[1])
            with open(f"{outdir}/{lib}.kicad_sym", "w") as fh:
                fh.write(dump(body) + "\n")
            rows.append(f'  (lib (name "{lib}")(type "KiCad")(uri "${{KIPRJMOD}}/{lib}.kicad_sym")(options "")'
                        f'(descr "DM40 reconstruction symbols"))')
        with open(f"{outdir}/sym-lib-table", "w") as fh:
            fh.write("(sym_lib_table\n  (version 7)\n" + "\n".join(rows) + "\n)\n")

    def title_block(self, title, company, rev, date, comments):
        tb = [Sym("title_block"), [Sym("title"), title]]
        if date:
            tb.append([Sym("date"), date])
        if rev:
            tb.append([Sym("rev"), rev])
        if company:
            tb.append([Sym("company"), company])
        for i, c in enumerate(comments, 1):
            tb.append([Sym("comment"), i, c])
        return tb

    def sheet_text(self, s, title, company, rev, date, comments):
        used = {}
        for p in s.parts + s.powers:
            used[p.lib.lib_id] = p.lib
        root = [Sym("kicad_sch"), [Sym("version"), Sym(FILE_VERSION)], [Sym("generator"), "eeschema"],
                [Sym("generator_version"), "10.0"], [Sym("uuid"), s.uuid], [Sym("paper"), s.paper],
                self.title_block(s.title, company, rev, date, comments),
                [Sym("lib_symbols")] + [used[k].node for k in sorted(used)]]
        path = f"/{self.root_uuid}/{s.uuid}"
        for j in s.junctions():
            root.append([Sym("junction"), [Sym("at"), j[0], j[1]], [Sym("diameter"), 0],
                         [Sym("color"), 0, 0, 0, 0], [Sym("uuid"), str(_uid())]])
        for n in s.noconn:
            root.append([Sym("no_connect"), [Sym("at"), n[0], n[1]], [Sym("uuid"), str(_uid())]])
        for a, b in s.wires:
            root.append([Sym("wire"), [Sym("pts"), [Sym("xy"), a[0], a[1]], [Sym("xy"), b[0], b[1]]],
                         [Sym("stroke"), [Sym("width"), 0], [Sym("type"), Sym("dash" if (a, b) in s.soft else "default")]],
                         [Sym("uuid"), str(_uid())]])
        for (kind, text, at, ang, shape) in s.labels:
            just = "left" if ang in (0, 90) else "right"
            e = [Sym(kind), text]
            if kind == "global_label":
                e.append([Sym("shape"), Sym(shape)])
            e += [[Sym("at"), at[0], at[1], ang], [Sym("fields_autoplaced"), Sym("yes")],
                  font_eff(1.27, just + " bottom" if kind == "label" else just), [Sym("uuid"), str(_uid())]]
            if kind == "global_label":
                e.append(prop("Intersheetrefs", "${INTERSHEET_REFS}", at[0], at[1], 0, hide=True))
            root.append(e)
        root += s.notes
        for p in s.parts + s.powers:
            root.append(self.sym_inst(p, path))
        return dump(root) + "\n"

    def sym_inst(self, p, path):
        ls = p.lib
        e = [Sym("symbol"), [Sym("lib_id"), ls.lib_id], [Sym("at"), p.x, p.y, p.rot]]
        if p.mirror:
            e.append([Sym("mirror"), Sym(p.mirror)])
        e += [[Sym("unit"), p.unit], [Sym("exclude_from_sim"), Sym("no")],
              [Sym("in_bom"), Sym("yes" if p.in_bom else "no")], [Sym("on_board"), Sym("yes")],
              [Sym("dnp"), Sym("yes" if p.dnp else "no")], [Sym("uuid"), p.uuid]]
        is_pwr = p.ref.startswith("#")
        rp, vp = self.field_pos(p)
        fa = 90 if p.rot in (90, 270) else 0

        def jus(j):
            # KiCad applies the symbol's rotation to a field's justification: at 90 and 180
            # degrees "left" renders as "right". Swap so the sheet shows what was asked for.
            if j and p.rot in (90, 180):
                return {"left": "right", "right": "left"}.get(j, j)
            return j
        e.append(prop("Reference", p.ref, rp[0], rp[1], fa, hide=is_pwr, justify=jus(rp[3])))
        e.append(prop("Value", p.value, vp[0], vp[1], fa, hide=vp[4] if len(vp) > 4 else False,
                      justify=jus(vp[3])))
        e.append(prop("Footprint", p.footprint, p.x, p.y, 0, hide=True))
        e.append(prop("Datasheet", p.props.get("Datasheet", ""), p.x, p.y, 0, hide=True))
        for k, v in p.props.items():
            if k == "Datasheet":
                continue
            e.append(prop(k, v, p.x, p.y, 0, hide=True))
        for num in sorted(p.pins, key=lambda s: (len(s), s)):
            e.append([Sym("pin"), num, [Sym("uuid"), str(_uid())]])
        e.append([Sym("instances"), [Sym("project"), self.name,
                                     [Sym("path"), path, [Sym("reference"), p.ref], [Sym("unit"), p.unit]]]])
        return e

    def field_pos(self, p):
        """Reference / value positions: explicit, or beside the body."""
        if p.ref.startswith("#"):
            ls = p.lib
            vp = find(ls.node, "property")
            # power: value under/over the symbol like KiCad does
            props = {pp[1]: pp for pp in findall(ls.node, "property")}
            va = props["Value"][3]
            dx, dy = xform(float(va[1]), float(va[2]), p.rot, p.mirror)
            return (p.x, p.y, 0, None), (p.x + dx, p.y + dy, 0, None)
        bb = p.bbox()
        if p.ref_pos is not None:
            rp = p.ref_pos
            rp = (p.x + rp[0], p.y + rp[1], 0, rp[2] if len(rp) > 2 else "left")
        if p.val_pos is not None:
            vp = p.val_pos
            vp = (p.x + vp[0], p.y + vp[1], 0, vp[2] if len(vp) > 2 else "left", vp[3] if len(vp) > 3 else False)
        if p.ref_pos is not None and p.val_pos is not None:
            return rp, vp
        if len(p.pins) > 3 and p.rot == 0 and not p.mirror:
            props = {pp[1]: pp for pp in findall(p.lib.node, "property")}
            res = []
            for k in ("Reference", "Value"):
                at = find(props[k], "at")
                eff = find(props[k], "effects")
                j = find(eff, "justify")
                res.append((p.x + float(at[1]), p.y - float(at[2]), 0, " ".join(j[1:]) if j else None))
            if p.ref_pos is None:
                rp = res[0]
            if p.val_pos is None:
                vp = res[1] + (False,)
            return rp, vp
        x0, y0, x1, y1 = bb
        w, h = x1 - x0, y1 - y0
        if h >= w:   # vertical part: text on the right
            cy = (y0 + y1) / 2
            arp = (x1 + 1.016, cy - 0.635 - 0.3, 0, "left")
            avp = (x1 + 1.016, cy + 1.905 - 0.3, 0, "left")
        else:        # horizontal part: ref above, value below
            cx = (x0 + x1) / 2
            arp = (cx, y0 - 1.27, 0, None)
            avp = (cx, y1 + 2.54, 0, None)
        return (rp if p.ref_pos is not None else arp), (vp if p.val_pos is not None else avp)

    def root_text(self, title, company, rev, date, comments):
        root = [Sym("kicad_sch"), [Sym("version"), Sym(FILE_VERSION)], [Sym("generator"), "eeschema"],
                [Sym("generator_version"), "10.0"], [Sym("uuid"), self.root_uuid], [Sym("paper"), "A3"],
                self.title_block(title, company, rev, date, comments), [Sym("lib_symbols")]]
        root += getattr(self, "root_notes", [])
        x, y = 30.48, 60.96
        for i, s in enumerate(self.sheets):
            sx, sy = x + (i % 4) * 88.9, y + (i // 4) * 50.8
            root.append([Sym("sheet"), [Sym("at"), sx, sy], [Sym("size"), 76.2, 30.48],
                         [Sym("exclude_from_sim"), Sym("no")], [Sym("in_bom"), Sym("yes")],
                         [Sym("on_board"), Sym("yes")], [Sym("dnp"), Sym("no")],
                         [Sym("fields_autoplaced"), Sym("yes")],
                         [Sym("stroke"), [Sym("width"), 0.1524], [Sym("type"), Sym("solid")]],
                         [Sym("fill"), [Sym("color"), 0, 0, 0, 0.0]],
                         [Sym("uuid"), s.uuid],
                         prop("Sheetname", s.title, sx, sy - 0.7, 0, justify="left bottom"),
                         prop("Sheetfile", s.filename, sx, sy + 31.1, 0, justify="left top"),
                         [Sym("instances"), [Sym("project"), self.name,
                                             [Sym("path"), f"/{self.root_uuid}", [Sym("page"), str(s.page)]]]]])
        root.append([Sym("sheet_instances"), [Sym("path"), "/", [Sym("page"), "1"]]])
        return dump(root) + "\n"


PRO_TEMPLATE = """{
  "meta": { "filename": "@NAME@.kicad_pro", "version": 3 },
  "schematic": {
    "drawing": {
      "default_line_thickness": 6.0,
      "default_text_size": 50.0,
      "field_names": [],
      "junction_size_choice": 3,
      "label_size_ratio": 0.375,
      "pin_symbol_size": 25.0,
      "text_offset_ratio": 0.15
    },
    "legacy_lib_dir": "",
    "legacy_lib_list": []
  },
  "sheets": [],
  "text_variables": {}
}
"""


# --------------------------------------------------------------------------
# verification with kicad-cli


def kicad_nets(netfile):
    s = parse(open(netfile).read())
    nets = find(s, "nets")
    out = {}
    for n in findall(nets, "net"):
        name = find(n, "name")[1]
        nodes = tuple(sorted((find(x, "ref")[1], find(x, "pin")[1]) for x in findall(n, "node")))
        out[name] = nodes
    return out


def verify(project, outdir):
    import subprocess
    root = f"{outdir}/{project.name}.kicad_sch"
    net = f"{outdir}/{project.name}.net"
    r = subprocess.run(["kicad-cli", "sch", "export", "netlist", "--format", "kicadsexpr", "-o", net, root],
                       capture_output=True, text=True)
    if r.returncode:
        print(r.stdout, r.stderr)
        raise SystemExit("netlist export failed")
    kn = kicad_nets(net)
    kset = {tuple(v) for v in kn.values() if not all(x[0].startswith("#") for x in v)}
    kset = {tuple(x for x in v if not x[0].startswith("#")) for v in kset}
    kset = {v for v in kset if v}
    mine = {tuple(v) for v in project.netlist()}
    ok = True
    for v in sorted(kset - mine):
        ok = False
        name = [k for k, vv in kn.items() if tuple(x for x in vv if not x[0].startswith('#')) == v]
        print("KiCad only:", name, v)
    for v in sorted(mine - kset):
        ok = False
        print("generator only:", v)
    erc = f"{outdir}/{project.name}-erc.rpt"
    subprocess.run(["kicad-cli", "sch", "erc", "--severity-all", "-o", erc, root], capture_output=True, text=True)
    print(open(erc).read()[-3000:])
    print("netlist match" if ok else "NETLIST MISMATCH")
    return kn


# --------------------------------------------------------------------------
# layout lint: text boxes against wires, bodies and other text

CW = 0.80   # character width / font size (KiCad stroke font, approx.)


def text_box(txt, x, y, size, justify, vcenter=True):
    lines = txt.split("\n")
    w = max(len(l) for l in lines) * size * CW
    h = len(lines) * size * 1.6
    if justify and "right" in justify:
        x0 = x - w
    elif justify and "left" in justify:
        x0 = x
    else:
        x0 = x - w / 2
    y0 = y - size / 2 if vcenter else y
    return (x0, y0, x0 + w, y0 + h if not vcenter else y0 + size)


def boxes_overlap(a, b, m=0.2):
    return a[0] < b[2] - m and b[0] < a[2] - m and a[1] < b[3] - m and b[1] < a[3] - m


def seg_in_box(a, b, bx, m=0.3):
    x0, y0, x1, y1 = bx[0] + m, bx[1] + m, bx[2] - m, bx[3] - m
    if a[0] == b[0]:
        return x0 < a[0] < x1 and min(a[1], b[1]) < y1 and max(a[1], b[1]) > y0
    return y0 < a[1] < y1 and min(a[0], b[0]) < x1 and max(a[0], b[0]) > x0


def lint(project):
    n = 0
    for s in project.sheets:
        items = []   # (kind, name, box)
        for p in s.parts:
            rp, vp = project.field_pos(p)
            hidden_val = len(vp) > 4 and vp[4]
            vert = p.rot in (90, 270)
            for (txt, pos, hid) in ((p.ref, rp, False), (p.value, vp, hidden_val)):
                if hid:
                    continue
                if vert:
                    # rotated field shown horizontally (angle 90 on a 90° symbol)
                    pass
                items.append(("field", f"{p.ref}:{txt}", text_box(txt, pos[0], pos[1], 1.27, pos[3])))
            bb = p.bbox()
            if bb:
                items.append(("body", p.ref, bb))
        for (t, x, y, size, bold) in s.texts:
            items.append(("note", t[:25], text_box(t, x, y, size, "left", vcenter=False)))
        for (kind, text, at, ang, shape) in s.labels:
            w = len(text) * 1.27 * CW + (3.0 if kind == "global_label" else 0.5)
            if ang == 0:
                bx = (at[0], at[1] - 1.0, at[0] + w, at[1] + 1.0)
            elif ang == 180:
                bx = (at[0] - w, at[1] - 1.0, at[0], at[1] + 1.0)
            elif ang == 90:
                bx = (at[0] - 1.0, at[1] - w, at[0] + 1.0, at[1])
            else:
                bx = (at[0] - 1.0, at[1], at[0] + 1.0, at[1] + w)
            items.append(("label", text, bx))
        for i, (k1, n1, b1) in enumerate(items):
            for (k2, n2, b2) in items[i + 1:]:
                if k1 == "body" and k2 == "body":
                    pass
                elif {k1, k2} == {"field", "body"} and n1.split(":")[0] == n2.split(":")[0]:
                    continue
                if boxes_overlap(b1, b2):
                    n += 1
                    print(f"{s.name}: {k1} '{n1}' overlaps {k2} '{n2}'")
            if k1 in ("field", "note", "label"):
                for a, b in s.wires:
                    if k1 == "label" and (a in _corners(b1) or b in _corners(b1)):
                        continue
                    if seg_in_box(a, b, b1):
                        if k1 == "label":
                            continue
                        n += 1
                        print(f"{s.name}: {k1} '{n1}' crosses wire {a}-{b}")
                        break
    print(f"lint: {n} overlaps")
    return n


def _corners(b):
    return []
