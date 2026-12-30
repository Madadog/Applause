// Before the program starts: its home folder, which the browser keeps.
//
// Everything the app would keep on a disk (settings, presets, projects, the
// copies a crash is recovered from) is under here, in memory, and written to the
// browser's own database whenever a file is closed, moved or removed.
if (!ENVIRONMENT_IS_PTHREAD) {
  Module.preRun = [].concat(Module.preRun ?? [], () => {
    const home = '/home/web_user';
    FS.mkdirTree(home);
    if (Module.forgetful) return;
    FS.mount(IDBFS, { autoPersist: true }, home);
    addRunDependency('home');
    FS.syncfs(true, (why) => {
      // Private windows may have none. Then it is all gone with the page.
      if (why) err(`nothing will be kept: ${why}`);
      removeRunDependency('home');
    });
  });
}
