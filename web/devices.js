// The page's half of the sound and MIDI devices (crates/io/src/web).
//
// All of it runs on the page's own thread, whoever calls: that is what
// `__proxy` says. No sample passes through here. `worklet.js` takes them from
// the program's memory, on the browser's audio thread.
addToLibrary({
  $applauseDevices__deps: ['$stringToNewUTF8', 'free'],
  $applauseDevices: {
    // By number: what `close` closes.
    open: new Map(),
    next: 1,
    midi: null,

    keep(it) {
      const id = this.next++;
      this.open.set(id, it);
      return id;
    },

    // An audio context with our module in it. Browsers keep one silent until
    // the page has been clicked or typed on, so it is woken by that.
    async context(rate) {
      const context = new AudioContext({ sampleRate: rate, latencyHint: 'interactive' });
      const wake = () => context.resume();
      const heard = ['pointerdown', 'pointerup', 'keydown'];
      heard.forEach((kind) => addEventListener(kind, wake, true));
      context.onstatechange = () => {
        if (context.state !== 'suspended') {
          heard.forEach((kind) => removeEventListener(kind, wake, true));
        }
        // A phone call, or a tab the system put to sleep.
        if (context.state === 'suspended' || context.state === 'interrupted') {
          heard.forEach((kind) => addEventListener(kind, wake, true));
        }
      };
      wake();
      await context.audioWorklet.addModule(locateFile('worklet.js'));
      return context;
    },
  },

  applause_audio_rate__proxy: 'sync',
  applause_audio_rate__deps: ['$applauseDevices'],
  applause_audio_rate: () => {
    if (!applauseDevices.rate) {
      const probe = new OfflineAudioContext(1, 1, 48000);
      applauseDevices.rate = probe.sampleRate;
      try {
        const context = new AudioContext();
        applauseDevices.rate = context.sampleRate;
        context.close();
      } catch {}
    }
    return applauseDevices.rate;
  },

  applause_audio_open__proxy: 'sync',
  applause_audio_open__deps: ['$applauseDevices'],
  applause_audio_open: (ring, rate) => {
    const it = { closed: false };
    applauseDevices
      .context(rate)
      .then((context) => {
        if (it.closed) return context.close();
        it.context = context;
        it.node = new AudioWorkletNode(context, 'applause-out', {
          numberOfInputs: 0,
          outputChannelCount: [2],
          processorOptions: { memory: wasmMemory, ring },
        });
        it.node.connect(context.destination);
      })
      .catch((why) => err(`no sound: ${why}`));
    return applauseDevices.keep(it);
  },

  applause_microphone_there__proxy: 'sync',
  applause_microphone_there: () => !!navigator.mediaDevices?.getUserMedia,

  applause_microphone_open__proxy: 'sync',
  applause_microphone_open__deps: ['$applauseDevices'],
  applause_microphone_open: (ring, rate, trouble) => {
    const it = { closed: false };
    const audio = {
      channelCount: { ideal: 2 },
      echoCancellation: false,
      noiseSuppression: false,
      autoGainControl: false,
    };
    (async () => {
      it.stream = await navigator.mediaDevices.getUserMedia({ audio });
      const context = await applauseDevices.context(rate);
      it.context = context;
      if (it.closed) return applauseDevices.close(it);
      it.node = new AudioWorkletNode(context, 'applause-in', {
        numberOfOutputs: 0,
        channelCount: 2,
        channelCountMode: 'explicit',
        processorOptions: { memory: wasmMemory, ring },
      });
      it.source = context.createMediaStreamSource(it.stream);
      it.source.connect(it.node);
    })().catch((why) => {
      const text = stringToNewUTF8(String(why.message ?? why));
      {{{ makeDynCall('vp', 'trouble') }}}(text);
      _free(text);
    });
    return applauseDevices.keep(it);
  },

  $applauseDevices__postset: `applauseDevices.close = (it) => {
    it.closed = true;
    it.node?.port.postMessage('stop');
    it.node?.disconnect();
    it.source?.disconnect();
    it.stream?.getTracks().forEach((track) => track.stop());
    it.context?.close();
  };`,

  applause_audio_close__proxy: 'sync',
  applause_audio_close__deps: ['$applauseDevices'],
  applause_audio_close: (id) => {
    const it = applauseDevices.open.get(id);
    applauseDevices.open.delete(id);
    if (it) applauseDevices.close(it);
  },

  // Asks to be let at them the first time, which the user answers later.
  applause_midi_ports__proxy: 'sync',
  applause_midi_ports__deps: ['$applauseDevices', '$stringToUTF8', '$lengthBytesUTF8'],
  applause_midi_ports: (to, room) => {
    if (!applauseDevices.midi) {
      applauseDevices.midi = { inputs: new Map() };
      navigator.requestMIDIAccess?.().then(
        (access) => (applauseDevices.midi = access),
        () => {},
      );
    }
    let text = '';
    for (const port of applauseDevices.midi.inputs.values()) {
      const more = `${(port.name || 'MIDI input').replaceAll('\n', ' ')}\n`;
      if (lengthBytesUTF8(text + more) < room) text += more;
    }
    return stringToUTF8(text, to, room);
  },

  applause_midi_open__proxy: 'sync',
  applause_midi_open__deps: ['$applauseDevices', '$UTF8ToString'],
  applause_midi_open: (name, heard, given) => {
    const want = UTF8ToString(name);
    const ports = [...(applauseDevices.midi?.inputs.values() ?? [])];
    const port = ports.find((p) => (p.name || 'MIDI input').replaceAll('\n', ' ') === want);
    if (!port) return 0;
    const hear = ({ data, timeStamp }) => {
      const bytes = data[0] | (data[1] << 8) | (data[2] << 16);
      {{{ makeDynCall('vpdii', 'heard') }}}(given, timeStamp * 1000, bytes, data.length);
    };
    port.addEventListener('midimessage', hear);
    port.open();
    return applauseDevices.keep({ port, hear });
  },

  applause_midi_close__proxy: 'sync',
  applause_midi_close__deps: ['$applauseDevices'],
  applause_midi_close: (id) => {
    const it = applauseDevices.open.get(id);
    applauseDevices.open.delete(id);
    it?.port.removeEventListener('midimessage', it.hear);
  },
});
