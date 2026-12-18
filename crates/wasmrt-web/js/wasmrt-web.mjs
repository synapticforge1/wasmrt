// SPDX-License-Identifier: MIT OR Apache-2.0
// EXPERIMENTAL (W19): the JavaScript side of wasmrt-web. Runs in a browser, Deno or Bun: nothing here is host-specific.
//
// - makeWasi(): a minimal WASI preview 1 for a wasm module, as a browser needs (it has none). stdout and stderr
//   are collected; read-only in-memory files can be preopened as "."; everything else answers an errno.
// - loadRunner(): loads wasmrt_web.wasm and wraps its exports (crates/wasmrt-web/src/lib.rs). Its `fs` is the
//   runner's own in-memory tree, which every guest it runs sees as "/", read-write, with wasmrt's WASI rules
//   (W19 step 3): that is where a guest's files are. makeWasi's files are only the runner's own, and it has none.

const E = { SUCCESS: 0, BADF: 8, INVAL: 28, NOENT: 44, NOSYS: 52, SPIPE: 70, NOTCAPABLE: 76 };

export class WasiExit extends Error {
  constructor(code) {
    super(`proc_exit(${code})`);
    this.code = code;
  }
}

/** A minimal WASI preview 1. `files`: Map of name -> Uint8Array, preopened read-only as "." (fd 3). */
export function makeWasi({ args = [], files = new Map() } = {}) {
  let memory = null;
  const out = { 1: [], 2: [] };
  const open = new Map(); // fd -> { data, pos }
  let nextFd = 4;
  const enc = new TextEncoder();
  const dv = () => new DataView(memory.buffer);
  const u8 = () => new Uint8Array(memory.buffer);
  const str = (p, n) => new TextDecoder().decode(u8().subarray(p, p + n));
  const name = (s) => s.replace(/^\.\//, "");
  const argBytes = args.map((a) => enc.encode(`${a}\0`));
  const stat = (ptr, type, size) => {
    u8().fill(0, ptr, ptr + 64);
    dv().setUint8(ptr + 16, type);
    dv().setBigUint64(ptr + 24, 1n, true);
    dv().setBigUint64(ptr + 32, BigInt(size), true);
  };
  const iovs = (p, n, f) => {
    let total = 0;
    for (let i = 0; i < n; i++) {
      const base = dv().getUint32(p + i * 8, true);
      const len = dv().getUint32(p + i * 8 + 4, true);
      const done = f(base, len);
      total += done;
      if (done < len) break;
    }
    return total;
  };
  const impl = {
    args_sizes_get(c, s) {
      dv().setUint32(c, argBytes.length, true);
      dv().setUint32(s, argBytes.reduce((t, b) => t + b.length, 0), true);
      return E.SUCCESS;
    },
    args_get(argv, buf) {
      for (const b of argBytes) {
        dv().setUint32(argv, buf, true);
        u8().set(b, buf);
        argv += 4;
        buf += b.length;
      }
      return E.SUCCESS;
    },
    environ_sizes_get(c, s) {
      dv().setUint32(c, 0, true);
      dv().setUint32(s, 0, true);
      return E.SUCCESS;
    },
    environ_get: () => E.SUCCESS,
    clock_time_get(id, _precision, ptr) {
      const ns = id === 0 ? BigInt(Date.now()) * 1000000n : BigInt(Math.round(performance.now() * 1e6));
      dv().setBigUint64(ptr, ns, true);
      return E.SUCCESS;
    },
    clock_res_get(_id, ptr) {
      dv().setBigUint64(ptr, 1000n, true);
      return E.SUCCESS;
    },
    random_get(p, n) {
      for (let i = 0; i < n; i += 65536) crypto.getRandomValues(u8().subarray(p + i, p + Math.min(n, i + 65536)));
      return E.SUCCESS;
    },
    fd_write(fd, p, n, nw) {
      if (fd !== 1 && fd !== 2) return E.BADF;
      const w = iovs(p, n, (b, l) => {
        out[fd].push(u8().slice(b, b + l));
        return l;
      });
      dv().setUint32(nw, w, true);
      return E.SUCCESS;
    },
    fd_read(fd, p, n, nr) {
      const f = open.get(fd);
      if (fd === 0) return dv().setUint32(nr, 0, true), E.SUCCESS;
      if (!f) return E.BADF;
      const r = iovs(p, n, (b, l) => {
        const chunk = f.data.subarray(f.pos, f.pos + l);
        u8().set(chunk, b);
        f.pos += chunk.length;
        return chunk.length;
      });
      dv().setUint32(nr, r, true);
      return E.SUCCESS;
    },
    fd_seek(fd, off, whence, ptr) {
      const f = open.get(fd);
      if (!f) return fd <= 2 ? E.SPIPE : E.BADF;
      if (whence > 2) return E.INVAL;
      const base = whence === 0 ? 0 : whence === 1 ? f.pos : f.data.length;
      const pos = base + Number(off);
      if (pos < 0) return E.INVAL; // a position before the start is INVAL, as in WASI; f.pos is unchanged
      f.pos = pos;
      dv().setBigUint64(ptr, BigInt(f.pos), true);
      return E.SUCCESS;
    },
    fd_close(fd) {
      return open.delete(fd) ? E.SUCCESS : E.BADF;
    },
    fd_fdstat_get(fd, ptr) {
      const type = fd <= 2 ? 2 : fd === 3 && files.size ? 3 : open.has(fd) ? 4 : -1;
      if (type < 0) return E.BADF;
      u8().fill(0, ptr, ptr + 24);
      dv().setUint8(ptr, type);
      dv().setBigUint64(ptr + 8, 0xffffffffffffffffn, true);
      dv().setBigUint64(ptr + 16, 0xffffffffffffffffn, true);
      return E.SUCCESS;
    },
    fd_filestat_get(fd, ptr) {
      const f = open.get(fd);
      if (f) return stat(ptr, 4, f.data.length), E.SUCCESS;
      if (fd <= 2) return stat(ptr, 2, 0), E.SUCCESS;
      if (fd === 3 && files.size) return stat(ptr, 3, 0), E.SUCCESS;
      return E.BADF;
    },
    fd_prestat_get(fd, ptr) {
      if (fd !== 3 || !files.size) return E.BADF;
      dv().setUint8(ptr, 0);
      dv().setUint32(ptr + 4, 1, true);
      return E.SUCCESS;
    },
    fd_prestat_dir_name(fd, p, n) {
      if (fd !== 3 || !files.size || n < 1) return E.BADF;
      u8()[p] = 0x2e;
      return E.SUCCESS;
    },
    path_open(dir, _df, p, n, oflags, _rb, _ri, _ff, fdOut) {
      if (dir !== 3 || !files.size) return E.BADF;
      const data = files.get(name(str(p, n)));
      if (!data) return oflags & 1 ? E.NOTCAPABLE : E.NOENT;
      const fd = nextFd++;
      open.set(fd, { data, pos: 0 });
      dv().setUint32(fdOut, fd, true);
      return E.SUCCESS;
    },
    path_filestat_get(dir, _flags, p, n, ptr) {
      if (dir !== 3 || !files.size) return E.BADF;
      const s = name(str(p, n));
      if (s === "." || s === "") return stat(ptr, 3, 0), E.SUCCESS;
      const data = files.get(s);
      return data ? (stat(ptr, 4, data.length), E.SUCCESS) : E.NOENT;
    },
    proc_exit(code) {
      throw new WasiExit(code);
    },
    sched_yield: () => E.SUCCESS,
  };
  return {
    out,
    text: (fd) => new TextDecoder().decode(concat(out[fd])),
    clear() {
      out[1].length = 0;
      out[2].length = 0;
    },
    setMemory(m) {
      memory = m;
    },
    /** The import object for `module`: every WASI import it declares, unimplemented ones answering NOSYS. */
    imports(module) {
      const ns = {};
      for (const i of WebAssembly.Module.imports(module)) {
        if (i.module === "wasi_snapshot_preview1" && i.kind === "function") ns[i.name] = impl[i.name] ?? (() => E.NOSYS);
      }
      return { wasi_snapshot_preview1: ns };
    },
  };
}

function concat(chunks) {
  const all = new Uint8Array(chunks.reduce((t, c) => t + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.length;
  }
  return all;
}

/** Load wasmrt_web.wasm (bytes or a compiled WebAssembly.Module) and wrap its exports. */
export async function loadRunner(source) {
  const module = source instanceof WebAssembly.Module ? source : await WebAssembly.compile(source);
  const wasi = makeWasi();
  const instance = await WebAssembly.instantiate(module, wasi.imports(module));
  const x = instance.exports;
  wasi.setMemory(x.memory);
  x._initialize();
  const enc = new TextEncoder();
  // The address first: making the buffer can grow the runner's memory, which detaches any view taken before it.
  const put = (bytes) => {
    const ptr = x.wr_buffer(bytes.length);
    new Uint8Array(x.memory.buffer, ptr, bytes.length).set(bytes);
  };
  const take = () => {
    const at = x.wr_buffer_at();
    const ptr = Number(at & 0xffffffffn);
    const len = Number(at >> 32n);
    return new Uint8Array(x.memory.buffer, ptr, len).slice();
  };
  const error = () => {
    x.wr_error();
    return new TextDecoder().decode(take());
  };
  return {
    wasi,
    /** The runner's own linear memory, in bytes (it never shrinks, so this is also its peak). */
    memoryBytes: () => x.memory.buffer.byteLength,
    instantiate(guest, { wasi: withWasi = false, args = [] } = {}) {
      if (withWasi) {
        const a = enc.encode(args.join("\0"));
        put(a);
        x.wr_set_args(a.length);
      }
      put(guest);
      const h = x.wr_instantiate(guest.length, withWasi ? 1 : 0);
      if (h < 0) throw new Error(error());
      return h;
    },
    /** Call an export with 8-byte arguments (BigInt; floats as their bits); returns the results as BigInt. */
    call(h, fn, args = []) {
      const n = enc.encode(fn);
      const b = new Uint8Array(n.length + args.length * 8);
      b.set(n);
      const dvb = new DataView(b.buffer);
      args.forEach((a, i) => dvb.setBigUint64(n.length + i * 8, BigInt.asUintN(64, BigInt(a)), true));
      put(b);
      const r = x.wr_call(h, n.length, args.length);
      if (r === -2) throw new WasiExit(x.wr_exit_code(h));
      if (r < 0) throw new Error(error());
      const res = new DataView(take().buffer);
      return Array.from({ length: r }, (_, i) => res.getBigInt64(i * 8, true));
    },
    exitCode: (h) => x.wr_exit_code(h),
    guestMemoryBytes: (h) => x.wr_memory_size(h),
    read(h, offset, len) {
      if (x.wr_memory_read(h, offset, len) < 0) throw new Error(error());
      return take();
    },
    write(h, offset, bytes) {
      put(bytes);
      if (x.wr_memory_write(h, offset, bytes.length) < 0) throw new Error(error());
    },
    /** Publish instance `h` under `name`: modules instantiated after this may import from it (as `--preload`). */
    define(h, name) {
      const n = enc.encode(name);
      put(n);
      if (x.wr_define(h, n.length) < 0) throw new Error(error());
    },
    /** Forget a handle; its memory returns at reset(), because every instance shares one store. */
    drop: (h) => x.wr_drop(h),
    /** Empty the store: every instance, name and handle. The files stay (see `fs`). */
    reset: () => x.wr_reset(),
    /**
     * The runner's files: one in-memory tree that every WASI guest sees as `/`. Paths are `/`-separated from
     * the root. Each call throws with the runner's message when it is refused.
     */
    fs: {
      /** Write a file (bytes or a string), making missing directories; an existing file is replaced. */
      put(path, data) {
        const p = enc.encode(path);
        const d = typeof data === "string" ? enc.encode(data) : data;
        const b = new Uint8Array(p.length + d.length);
        b.set(p);
        b.set(d, p.length);
        put(b);
        if (x.wr_fs_put(p.length, d.length) < 0) throw new Error(error());
      },
      /** A file's bytes. */
      get(path) {
        const p = enc.encode(path);
        put(p);
        if (x.wr_fs_get(p.length) < 0) throw new Error(error());
        return take();
      },
      /** A file's text (UTF-8). */
      text(path) {
        return new TextDecoder().decode(this.get(path));
      },
      /** Make a directory and any missing parents. */
      mkdir(path) {
        const p = enc.encode(path);
        put(p);
        if (x.wr_fs_mkdir(p.length) < 0) throw new Error(error());
      },
      /** Remove a file, or a directory and everything beneath it. */
      remove(path) {
        const p = enc.encode(path);
        put(p);
        if (x.wr_fs_remove(p.length) < 0) throw new Error(error());
      },
      /** Every entry, each directory before what it holds: `[{ path, dir, size }]`. */
      list() {
        const n = x.wr_fs_list();
        const b = take();
        const dv = new DataView(b.buffer);
        const out = [];
        let at = 0;
        for (let i = 0; i < n; i++) {
          const len = dv.getUint32(at + 9, true);
          out.push({
            path: new TextDecoder().decode(b.subarray(at + 13, at + 13 + len)),
            dir: b[at] === 1,
            size: Number(dv.getBigUint64(at + 1, true)),
          });
          at += 13 + len;
        }
        return out;
      },
    },
  };
}
