// The page's half of the window (crates/studio/src/web): what is done to the
// canvas, told to the program, and what the program asks of the page.
//
// All of it runs on the page's own thread. The program draws on the canvas from
// another, and hears of what is told here at its next frame.
addToLibrary({
  $applauseWindow__deps: ['$stringToNewUTF8', 'free', '$applauseFiles'],
  $applauseWindow: {
    unsaved: false,

    listen(tell) {
      const canvas = document.getElementById('canvas');
      const mac = /Mac|iP(hone|ad|od)/.test(navigator.platform);
      const say = (kind, { x = 0, y = 0, n = 0, mods = 0, text } = {}) => {
        const at = text === undefined ? 0 : stringToNewUTF8(text);
        tell(kind, x, y, n, mods, at);
        if (at) _free(at);
      };
      const mods = (e) =>
        (e.altKey ? 1 : 0) |
        (e.ctrlKey ? 2 : 0) |
        (e.shiftKey ? 4 : 0) |
        (mac && e.metaKey ? 8 : 0) |
        ((mac ? e.metaKey : e.ctrlKey) ? 16 : 0);
      const place = (e) => {
        const box = canvas.getBoundingClientRect();
        return { x: e.clientX - box.left, y: e.clientY - box.top };
      };

      const size = () => {
        const box = canvas.getBoundingClientRect();
        say(0, { x: box.width, y: box.height, n: Math.round(devicePixelRatio * 1000) });
      };
      new ResizeObserver(size).observe(canvas);
      addEventListener('resize', size);
      size();

      // A mouse, a pen or a finger: the first finger is the mouse as well.
      const touch = (phase, e) => {
        if (e.pointerType !== 'touch') return;
        say(11, { ...place(e), n: phase | ((e.pointerId & 0xffff) << 8), mods: mods(e) });
      };
      const mouse = (e) => e.pointerType !== 'touch' || e.isPrimary;
      canvas.addEventListener('pointerdown', (e) => {
        canvas.focus();
        canvas.setPointerCapture(e.pointerId);
        touch(0, e);
        if (mouse(e)) {
          say(1, { ...place(e), mods: mods(e) });
          say(2, { ...place(e), n: e.button | 0x100, mods: mods(e) });
        }
        e.preventDefault();
      });
      let down = 0;
      canvas.addEventListener('pointermove', (e) => {
        touch(1, e);
        if (!mouse(e)) return;
        // A second button does not begin a second press, it moves the first.
        if (down !== e.buttons && e.button >= 0) {
          const bit = [1, 4, 2, 8, 16][e.button];
          const held = e.buttons & bit ? 0x100 : 0;
          say(2, { ...place(e), n: e.button | held, mods: mods(e) });
        }
        down = e.buttons;
        // Every place it was since the last frame, for a line drawn by hand.
        const all = e.buttons ? (e.getCoalescedEvents?.() ?? []) : [];
        for (const at of all.length ? all : [e]) say(1, { ...place(at), mods: mods(e) });
      });
      const up = (e) => {
        touch(e.type === 'pointerup' ? 2 : 3, e);
        down = 0;
        if (!mouse(e)) return;
        say(2, { ...place(e), n: Math.max(e.button, 0), mods: mods(e) });
        if (e.pointerType === 'touch') say(3);
      };
      canvas.addEventListener('pointerup', up);
      canvas.addEventListener('pointercancel', up);
      canvas.addEventListener('pointerleave', (e) => e.buttons || say(3));
      canvas.addEventListener('contextmenu', (e) => e.preventDefault());
      canvas.addEventListener(
        'wheel',
        (e) => {
          say(1, { ...place(e), mods: mods(e) });
          say(4, { x: -e.deltaX, y: -e.deltaY, n: e.deltaMode, mods: mods(e) });
          e.preventDefault();
        },
        { passive: false },
      );

      // The browser keeps the keys that are about the page itself.
      const browsers = (e) =>
        e.key === 'F11' ||
        e.key === 'F12' ||
        ((e.ctrlKey || e.metaKey) && e.shiftKey && 'ijcIJC'.includes(e.key)) ||
        ((e.ctrlKey || e.metaKey) && !e.shiftKey && 'rR'.includes(e.key));
      const key = (e, pressed) => {
        if (e.isComposing || browsers(e)) return;
        const command = mac ? e.metaKey : e.ctrlKey;
        const letter = e.key.toLowerCase();
        // These three are not keys to the app. The last brings its text, below.
        if (command && !e.altKey && !e.shiftKey && 'cxv'.includes(letter)) {
          if (pressed && letter !== 'v') {
            say(letter === 'c' ? 12 : 13, { mods: mods(e) });
            e.preventDefault();
          }
          return;
        }
        const n = (pressed ? 1 : 0) | (e.repeat ? 2 : 0);
        say(5, { n, mods: mods(e), text: `${e.key}\n${e.code}` });
        // What Alt Gr makes is text, though Windows calls it Ctrl and Alt.
        const plain = (!e.ctrlKey && !e.metaKey) || e.getModifierState('AltGraph');
        if (pressed && plain && [...e.key].length === 1) {
          say(6, { mods: mods(e), text: e.key });
        }
        e.preventDefault();
      };
      addEventListener('keydown', (e) => key(e, true));
      addEventListener('keyup', (e) => key(e, false));
      addEventListener('paste', (e) => {
        say(7, { text: e.clipboardData?.getData('text/plain') ?? '' });
        e.preventDefault();
      });

      addEventListener('focus', () => say(8, { n: 1 }));
      addEventListener('blur', () => say(8, { n: 0 }));

      addEventListener('dragover', (e) => {
        e.preventDefault();
        say(1, { ...place(e), mods: mods(e) });
        say(9, { n: e.dataTransfer.items.length });
      });
      addEventListener('dragleave', (e) => e.relatedTarget || say(9));
      addEventListener('drop', async (e) => {
        e.preventDefault();
        const at = { ...place(e), mods: mods(e) };
        const files = [...e.dataTransfer.files];
        const paths = await applauseFiles.keep(applauseFiles.dropped, files);
        if (paths.length) say(10, { ...at, text: paths.join('\n') });
        else say(9);
      });

      addEventListener('beforeunload', (e) => {
        if (applauseWindow.unsaved) e.preventDefault();
      });
      canvas.focus();
    },
  },

  applause_window_open__proxy: 'sync',
  applause_window_open__deps: ['$applauseWindow'],
  applause_window_open: (heard) =>
    applauseWindow.listen((kind, x, y, n, mods, text) =>
      {{{ makeDynCall('viddiip', 'heard') }}}(kind, x, y, n, mods, text),
    ),

  applause_window_ready__proxy: 'async',
  applause_window_ready: () => Module.onReady?.(),

  applause_window_cursor__proxy: 'sync',
  applause_window_cursor__deps: ['$UTF8ToString'],
  applause_window_cursor: (css) => {
    document.getElementById('canvas').style.cursor = UTF8ToString(css);
  },

  applause_window_title__proxy: 'sync',
  applause_window_title__deps: ['$UTF8ToString'],
  applause_window_title: (title) => {
    document.title = UTF8ToString(title);
  },

  applause_window_unsaved__proxy: 'sync',
  applause_window_unsaved__deps: ['$applauseWindow'],
  applause_window_unsaved: (is) => {
    applauseWindow.unsaved = !!is;
  },

  applause_window_copy__proxy: 'sync',
  applause_window_copy__deps: ['$UTF8ToString'],
  applause_window_copy: (text) => {
    navigator.clipboard?.writeText(UTF8ToString(text)).catch(() => {});
  },

  applause_window_visit__proxy: 'sync',
  applause_window_visit__deps: ['$UTF8ToString'],
  applause_window_visit: (url) => {
    open(UTF8ToString(url), '_blank', 'noopener');
  },

  $applauseFiles__deps: ['$FS'],
  $applauseFiles: {
    dropped: '/home/web_user/Dropped here',

    // Write the computer's `files` into `dir`. Returns their paths.
    async keep(dir, files) {
      const paths = [];
      for (const file of files) {
        // A folder cannot be read, and is left out.
        const bytes = await file.arrayBuffer().catch(() => null);
        if (!bytes) continue;
        const path = `${dir}/${file.name.replaceAll('/', '_')}`;
        FS.mkdirTree(dir);
        FS.writeFile(path, new Uint8Array(bytes));
        paths.push(path);
      }
      return paths;
    },
  },

  applause_files_fetch__proxy: 'sync',
  applause_files_fetch__deps: ['$applauseFiles', '$UTF8ToString', '$stringToNewUTF8', 'free'],
  applause_files_fetch: (dir, endings, done) => {
    const into = UTF8ToString(dir);
    const kinds = UTF8ToString(endings).split('\n').filter(Boolean);
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = true;
    input.accept = kinds.map((kind) => `.${kind}`).join(',');
    input.onchange = async () => {
      const paths = await applauseFiles.keep(into, [...input.files]);
      const text = stringToNewUTF8(paths.map((p) => p.slice(p.lastIndexOf('/') + 1)).join('\n'));
      {{{ makeDynCall('vp', 'done') }}}(text);
      _free(text);
    };
    input.click();
  },

  applause_files_give__proxy: 'sync',
  applause_files_give__deps: ['$FS', '$UTF8ToString'],
  applause_files_give: (path) => {
    const from = UTF8ToString(path);
    let data;
    try {
      data = FS.readFile(from);
    } catch (why) {
      // Gone since. Thrown from here, it would end the program.
      return err(`no download of ${from}: ${why.message ?? why}`);
    }
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([data]));
    link.download = from.slice(from.lastIndexOf('/') + 1);
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
  },
});
