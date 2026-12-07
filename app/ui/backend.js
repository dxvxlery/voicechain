(function () {
  const T = window.__TAURI__;

  const real = T && {
    available: true,
    listDevices: () => T.core.invoke('list_devices'),
    getSettings: () => T.core.invoke('get_settings'),
    takeIssues: () => T.core.invoke('take_issues'),
    getEngineStatus: () => T.core.invoke('get_engine_status'),
    setAudio: (cfg) => T.core.invoke('set_audio', { cfg }),
    setControl: (name, value) => T.core.invoke('set_control', { name, value }),
    getControls: () => T.core.invoke('get_controls'),
    setModule: (id, enabled) => T.core.invoke('set_module', { id, enabled }),
    setParam: (id, key, value) => T.core.invoke('set_param', { id, key, value }),
    setEqBand: (index, freq, gain, q) => T.core.invoke('set_eq_band', { index, freq, gain, q }),
    getState: () => T.core.invoke('get_state'),
    listPresets: (scope) => T.core.invoke('list_presets', { scope }),
    savePreset: (scope, name) => T.core.invoke('save_preset', { scope, name }),
    loadPreset: (scope, name) => T.core.invoke('load_preset', { scope, name }),
    setChain: (chain) => T.core.invoke('set_chain', { chain }),
    setPostTone: (on) => T.core.invoke('set_post_tone', { on }),
    voiceCaptureStart: () => T.core.invoke('voice_capture_start'),
    voiceCaptureStatus: () => T.core.invoke('voice_capture_status'),
    voiceCaptureCancel: () => T.core.invoke('voice_capture_cancel'),
    voiceCaptureFinish: (goals) => T.core.invoke('voice_capture_finish', { goals }),
    setAppSettings: (autostart, startMinimized, hotkeys) => T.core.invoke('set_app_settings', { autostart, startMinimized, hotkeys }),
    finishSetup: () => T.core.invoke('finish_setup'),
    exportPresets: (current) => T.core.invoke('export_presets', { current: current ?? null }),
    importPresets: (text) => T.core.invoke('import_presets', { text }),
    onMeters: (cb) => T.event.listen('meters', (e) => cb(e.payload)),
    onEngine: (cb) => T.event.listen('engine', (e) => cb(e.payload)),
    onControls: (cb) => T.event.listen('controls', (e) => cb(e.payload)),
    onState: (cb) => T.event.listen('state', (e) => cb(e.payload)),
    onDevices: (cb) => T.event.listen('devices', () => cb()),
    onWarning: (cb) => T.event.listen('warning', (e) => cb(e.payload)),
    getAsioInfo: () => T.core.invoke('get_asio_info'),
    openAsioPanel: () => T.core.invoke('open_asio_panel'),
  };

  window.VC = real || mock();

  function mock() {
    // Defaults and built-in presets come from schema.js, generated from the Rust crate that the
    // real backend uses, so the mock cannot drift from it.
    const SCHEMA = window.VC_SCHEMA;
    const copy = (v) => JSON.parse(JSON.stringify(v));
    const band = (f, g, q, on = true) => ({ f, g, q, on });
    const defaults = () => copy(SCHEMA.defaults);
    const modulePresets = Object.fromEntries(Object.entries(SCHEMA.modulePresets).map(([id, list]) => [id, Object.fromEntries(list.map((p) => [p.name, p.values]))]));
    const describe = (list) => list.map(({ name, description }) => ({ name, description, builtin: true }));
    const solo = { eq: null, mb: null };
    const dev = (id, name, isDefault = false) => ({ id, name, isDefault, channels: 2, sampleRate: 48000 });
    const devices = {
      inputs: [dev('in-1', 'Focusrite USB (Analogue 1 + 2)', true), dev('in-2', 'Микрофон (Realtek Audio)')],
      outputs: [dev('out-1', 'Focusrite USB (Speakers)', true), dev('out-2', 'Динамики (Realtek Audio)'), dev('cable', 'CABLE Input (VB-Audio Virtual Cable)')],
      cable: dev('cable', 'CABLE Input (VB-Audio Virtual Cable)'),
      asio: ['Focusrite USB ASIO'],
    };
    const asioOn = () => settings.mode === 'asio' && !!settings.asioDriver;
    const asioInfo = () => ({
      driver: settings.asioDriver, inputs: ['Analogue 1', 'Analogue 2'], outputs: ['Output 1', 'Output 2', 'Output 3', 'Output 4'],
      bufferFrames: settings.bufferFrames, minBuffer: 16, maxBuffer: 1024, sampleRate: 48000,
    });
    const state = { chain: defaults(), controls: { bypass: false, cableMuted: false }, userPresets: {} };
    const settings = {
      inputId: null, inputChannel: null, monitorId: null, cableId: null, mode: 'shared', bufferFrames: 128,
      asioDriver: null, asioInput: 0, asioOutput: 0,
      inputGainDb: 0, monitorEnabled: true, monitorGainDb: -6, monitorRaw: false, cableEnabled: true, cableGainDb: 0,
      autostart: false, startMinimized: true, setupDone: location.hash.includes('setup') ? false : true,
      hotkeys: { muteCable: 'Ctrl+Alt+M', bypass: 'Ctrl+Alt+B' }, chainPreset: 'Стрим',
    };
    // Preview only: open the page with #stress to see dropouts while the buffer is below 256.
    const stressed = () => location.hash.includes('stress') && settings.mode !== 'shared' && settings.bufferFrames < 256;
    let xruns = 0, xrunAt = 0;
    const mockXruns = () => {
      if (stressed() && Date.now() - xrunAt > 1500) { xruns++; xrunAt = Date.now(); }
      return xruns;
    };
    const listeners = { meters: [], engine: [], controls: [], state: [], devices: [] };
    const on = (name) => (cb) => { listeners[name].push(cb); return Promise.resolve(() => { listeners[name] = listeners[name].filter((x) => x !== cb); }); };
    const fire = (name, payload) => listeners[name].forEach((cb) => cb(payload));
    const ok = (v) => Promise.resolve(v === undefined ? null : JSON.parse(JSON.stringify(v)));
    const list = (scope) => {
      const builtin = describe(scope === 'chain' ? SCHEMA.chainPresets : SCHEMA.modulePresets[scope] || []);
      return builtin
        .concat(Object.keys(state.userPresets[scope] || {}).map((name) => ({ name, description: 'Свой пресет', builtin: false })));
    };

    // Two steady rings of the "room": they sound only with the voice and build up while it lasts.
    const RINGS = [{ f: 480, db: 9, prom: 3.6 }, { f: 2200, db: 11, prom: 4.4 }];
    const SP = SCHEMA.spectrum;
    const binF = (i) => SP.fMin * Math.pow(SP.fMax / SP.fMin, i / (SP.bins - 1));
    const ringCut = (f) => {
      const r = state.chain.res;
      if (!r.enabled) return 0;
      const b = r.bands.find((x) => x.on && Math.abs(Math.log2(x.f / f)) < 0.12);
      return b ? Math.min(r.depth, 9) : 0;
    };
    let t = 0, levGain = 0, persist = 0, nyGr = 0;
    setInterval(() => {
      if (!listeners.meters.length) return;
      t += 0.033;
      const talk = Math.sin(t * 0.9) > -0.2;
      persist = Math.max(0, Math.min(1, persist + (talk ? 0.012 : -0.004)));
      // A breath in the middle of each pause.
      const breathy = !talk && Math.abs(Math.sin(t * 0.45)) < 0.25;
      const level = talk ? -20 + Math.sin(t * 27) * 5 - 6 * Math.max(0, Math.sin(t * 0.21)) : breathy ? -44 + Math.random() * 3 : -60;
      const pitch = 1 + 0.06 * Math.sin(t * 2.3);
      const spec = (gain, after) => Array.from({ length: SP.bins }, (_, i) => {
        const f = binF(i);
        let voice = talk ? -30 - 6 * Math.abs(Math.log2(f / 400)) + 3 * Math.sin(Math.log2(f / (130 * pitch)) * Math.PI * 2) : -120;
        if (talk) RINGS.forEach((r) => { const d = Math.log2(f / r.f) / 0.09; voice += (r.db - (after ? ringCut(r.f) : 0)) * persist * Math.exp(-d * d / 2); });
        const noise = -66 - 2 * Math.log2(f / 1000) + gain;
        return 10 * Math.log10(10 ** (voice / 10) + 10 ** (noise / 10)) + (Math.random() - 0.5) * 2;
      });
      const resHeat = Array.from({ length: SP.bins }, (_, i) => {
        const f = binF(i);
        let hv = 0;
        RINGS.forEach((r) => { const d = Math.log2(f / r.f) / 0.1; hv += 5 * persist * Math.exp(-d * d / 2); });
        return Math.max(0, hv + (Math.random() - 0.5) * 0.3);
      });
      const liveRes = persist > 0.15 ? RINGS.map((r) => ({ f: r.f * (1 + (Math.random() - 0.5) * 0.01), prom: +(r.prom * (0.8 + 0.2 * persist)).toFixed(1), persist: +persist.toFixed(2) })) : [];
      const ny = state.chain.ny;
      nyGr += ((ny.enabled && talk ? 4 + ny.drive * 0.18 + Math.sin(t * 9) * 2.5 : 0) - nyGr) * (0.1 + ny.speed / 400);
      const out = state.controls.bypass ? level : Math.min(-1, level + 4);
      // Multiband: each band sees a bit less of the voice than the one below it.
      const mb = state.chain.mb, mbGr = Array(SCHEMA.mbMaxBands).fill(0);
      if (mb.enabled && talk) for (let i = 0; i < mb.count; i++) {
        const b = mb.bands[i]; if (!b.on) continue;
        const lv = level + 10 - 4 * i + Math.sin(t * 5 + i) * 3;
        mbGr[i] = Math.max(0, lv - b.thr) * (1 - 1 / b.ratio) * mb.mix / 100;
      }
      const ch = state.chain;
      const breathGr = ch.breath.enabled && breathy ? ch.breath.amt * 0.2 : 0;
      // Leveler: positive is reduction, negative while it raises the voice; it holds in pauses.
      if (ch.lev.enabled && level > ch.lev.floor) {
        const want = Math.max(-ch.lev.range, Math.min(ch.lev.range, ch.lev.target - level));
        levGain += (want - levGain) * (0.01 + ch.lev.speed / 100 * 0.06);
      } else if (!ch.lev.enabled) levGain = 0;
      const resGr = ch.res.bands.map((b, i) => (ch.res.enabled && b.on && talk
        ? ch.res.depth * Math.max(0, Math.min(1, 0.5 + 0.5 * Math.sin(t * 3 + i * 1.7) - (1 - ch.res.sens / 100) * 0.6)) : 0));
      fire('meters', {
        inputPeakDb: level + 4, inputRmsDb: level, inputClip: false,
        monitorPeakDb: out + settings.monitorGainDb, cablePeakDb: state.controls.cableMuted ? -120 : out,
        xruns: mockXruns(), latencyProcessMs: state.chain.lim.enabled ? state.chain.lim.look : 0, cableLatencyMs: 10,
        ...(asioOn()
          ? { latencyInMs: settings.bufferFrames / 48 + 0.6, latencyOutMs: settings.bufferFrames / 48 + 1.3 }
          : settings.mode === 'exclusive' ? { latencyInMs: 2.7, latencyOutMs: 3.4 } : { latencyInMs: 10, latencyOutMs: 20.7 }),
        sampleRate: 48000, periodFrames: settings.mode === 'shared' ? 128 : settings.bufferFrames, callbackLoad: stressed() ? 0.5 : 0.06,
        callbackLoadPeak: stressed() ? 0.7 + Math.random() * 0.4 : 0.08 + Math.random() * 0.06,
        gainReduction: [talk ? 0 : -24, -12, 0, 0, 0, talk ? -6 : 0, 0, 0, Math.max(...mbGr), breathGr, -levGain, Math.max(...resGr), 0, 0, Math.max(0, nyGr)],
        mbGainReduction: mbGr,
        resGainReduction: resGr,
        spectrumBefore: spec(0, false), spectrumAfter: spec(state.controls.bypass ? 0 : -14, !state.controls.bypass), lufs: talk ? -18 : -45,
        resHeat, liveRes,
      });
    }, 33);

    // Voice capture for the setup wizard: 3 s of room noise, then speech with short pauses.
    let cap = null;
    const capStatus = () => {
      const s = Math.min(60, (Date.now() - cap.t0) / 1000), speaking = s > 3 && Math.sin(s * 1.7) > -0.75;
      cap.speech = Math.max(cap.speech, s <= 3 ? 0 : (s - 3) * 0.82);
      return {
        seconds: +s.toFixed(2), speechSeconds: +cap.speech.toFixed(2),
        levelDb: speaking ? -18 + Math.sin(s * 23) * 6 : -61 + Math.random() * 2, noiseDb: -62,
        clipped: s > 9 && s < 10.5,
      };
    };
    const curve = (fn) => Array.from({ length: 48 }, (_, i) => +fn(50 * Math.pow(16000 / 50, i / 47)).toFixed(2));
    const bump = (f, f0, w, g) => { const d = Math.log2(f / f0) / w; return g * Math.exp(-d * d / 2); };
    function suggest(goals) {
      const ch = JSON.parse(JSON.stringify(state.chain)), a = goals.accents || {}, x = goals.fixes || {}, k = goals.strength ?? 0.7;
      ch.hpf = { enabled: true, freq: 70, slope: 18 };
      ch.mic = { enabled: goals.mic !== 'none' || goals.room !== 'neutral', model: goals.mic || 'none', room: goals.room || 'neutral', strength: Math.round(60 + 40 * k), proximity: x.boom ? 40 : 10 };
      ch.nr = { enabled: true, amt: Math.round((x.noise ? 55 : 35) * (0.6 + 0.4 * k)), sens: 50 };
      ch.res = { enabled: true, depth: 6, sens: 55, speed: 50, bands: [{ f: 480, q: 7, on: true }, { f: 2200, q: 8, on: true }, { f: 800, q: 6, on: false }, { f: 1500, q: 6, on: false }, { f: 3500, q: 6, on: false }, { f: 5000, q: 6, on: false }] };
      ch.deess = { enabled: true, thr: x.sibilance ? -30 : -24, freq: 6800, range: x.sibilance ? -9 : -6 };
      ch.eq.bands = [band(110, a.deep ? 3 : 1, 0.7), band(320, x.boom ? -4 : -2, 1.2), band(3200, a.bright ? 3 : 1.5, 1), band(11000, a.air ? 3 : 1.5, 0.7)];
      ch.comp = { enabled: true, thr: -26, ratio: goals.usage === 'radio' ? 4 : 3, att: 4, rel: 110, knee: 6, makeup: 6, mix: 100 };
      ch.ny = { enabled: goals.usage === 'radio' || !!a.dense, drive: 55, blend: Math.round(20 + 15 * k), tone: 45, speed: 55 };
      ch.breath = { enabled: !!x.breath, amt: 55, sens: 50 };
      ch.lev = { enabled: !!x.level, target: -18, range: 9, speed: 40, floor: -50 };
      ch.exc = { enabled: !!a.air, freq: 6000, drive: 30, mix: 20, mode: 'tube' };
      ch.post_tone = goals.usage === 'radio' || !!a.dense;
      return ch;
    }

    return {
      setChain: (chain) => {
        if (!chain || typeof chain !== 'object') return Promise.reject('Пустая цепочка');
        const next = defaults();
        Object.keys(next).forEach((id) => { if (id !== 'post_tone' && chain[id]) next[id] = { ...next[id], ...copy(chain[id]) }; });
        next.post_tone = !!chain.post_tone;
        state.chain = next; solo.eq = null; solo.mb = null; settings.chainPreset = null;
        fire('state', state.chain);
        return ok(state.chain);
      },
      voiceCaptureStart: () => { cap = { t0: Date.now(), speech: 0 }; return ok(); },
      voiceCaptureStatus: () => (cap ? ok(capStatus()) : Promise.reject('Запись не идёт')),
      voiceCaptureCancel: () => { cap = null; return ok(); },
      voiceCaptureFinish: (goals) => {
        if (!cap) return Promise.reject('Запись не идёт');
        const st = capStatus(); cap = null;
        if (st.speechSeconds < 8) return new Promise((_, rej) => setTimeout(() => rej('Слишком мало речи: ' + Math.round(st.speechSeconds) + ' с. Почитай текст ещё немного.'), 600));
        const voice = (f) => -6 * Math.abs(Math.log2(f / 300)) * 0.8 + bump(f, 480, 0.12, 4) + bump(f, 2200, 0.1, 5) - (f > 6000 ? 4 * Math.log2(f / 6000) : 0);
        const target = (f) => -4 * Math.abs(Math.log2(f / 350)) * 0.55 + bump(f, 120, 0.6, goals.accents?.deep ? 3 : 1) + bump(f, 3500, 0.7, 2) + (f > 8000 ? 1 : 0);
        return new Promise((resolve) => setTimeout(() => resolve({
          voiceType: 'баритон', f0: 112, f0Low: 94, f0High: 151,
          noiseDb: -62, speechDb: -20, snr: 42,
          resonances: [{ f: 480, q: 7, prom: 3.6 }, { f: 2200, q: 8, prom: 4.4 }],
          sibilanceHz: 6800, breathsPerMin: 14,
          notes: [
            'Голос низкий и плотный — низ не режем, только убираем гул ниже 70 Гц.',
            'Комната звенит на 480 Гц и 2.2 кГц — эти частоты отданы антирезонансу.',
            'Шипящие около 6.8 кГц — де-эссер настроен на них.',
            'Фон тихий (−62 дБ), шумодав работает мягко.',
          ],
          gridHz: curve((f) => f),
          voiceDb: curve(voice),
          targetDb: curve(target),
          predictedDb: curve((f) => voice(f) + 0.8 * (target(f) - voice(f))),
          chain: suggest(goals),
        }), 1200));
      },
      available: false,
      listDevices: () => ok(devices),
      getAsioInfo: () => ok(asioOn() ? asioInfo() : null),
      openAsioPanel: () => (asioOn() ? ok() : Promise.reject('Панель доступна, когда звук идёт через ASIO')),
      onWarning: () => Promise.resolve(() => {}),
      getSettings: () => ok({ ...settings, chain: state.chain }),
      takeIssues: () => ok([]),
      getEngineStatus: () => ok({ running: true, message: null }),
      setAudio: (cfg) => { Object.assign(settings, cfg); return ok(); },
      setControl: (name, value) => {
        const map = { input_gain_db: 'inputGainDb', monitor_enabled: 'monitorEnabled', monitor_gain_db: 'monitorGainDb', cable_enabled: 'cableEnabled', cable_gain_db: 'cableGainDb', monitor_raw: 'monitorRaw' };
        if (name === 'monitor_audition') return ok();
        if (name === 'bypass') state.controls.bypass = !!value;
        else if (name === 'cable_muted') state.controls.cableMuted = !!value;
        else if (map[name]) settings[map[name]] = value;
        else return Promise.reject('Неизвестная настройка «' + name + '»');
        if (name === 'bypass' || name === 'cable_muted') fire('controls', { ...state.controls });
        return ok();
      },
      getControls: () => ok(state.controls),
      setPostTone: (on) => { state.chain.post_tone = !!on; settings.chainPreset = null; return ok(state.chain); },
      setModule: (id, enabled) => { state.chain[id].enabled = enabled; settings.chainPreset = null; return ok(); },
      setParam: (id, key, value) => {
        if (key === 'solo') {
          if (!(id in solo)) return Promise.reject('Соло есть только у эквалайзера и мультибенда');
          solo[id] = value === null ? null : value;
          return ok();
        }
        if (id === 'eq' && key === 'bands') state.chain.eq.bands = value.map((b) => band(b.f, b.g, b.q, b.on !== false));
        else if (id === 'mb' && key === 'count') {
          if (value !== state.chain.mb.count) state.chain.mb.xo = SCHEMA.mbCrossovers[value].slice();
          state.chain.mb.count = value;
        } else if (id === 'mb' && key === 'xo') value.forEach((x, i) => { state.chain.mb.xo[i] = Math.min(16000, Math.max(30, x)); });
        else if (id === 'mb' && key === 'bands') value.forEach((b, i) => { state.chain.mb.bands[i] = { ...state.chain.mb.bands[i], ...b }; });
        else state.chain[id][key] = value;
        settings.chainPreset = null;
        return ok();
      },
      setEqBand: (index, freq, gain, q) => { state.chain.eq.bands[index] = band(freq, gain, q, state.chain.eq.bands[index].on); settings.chainPreset = null; return ok(); },
      getState: () => ok(state.chain),
      listPresets: (scope) => ok(list(scope)),
      savePreset: (scope, name) => {
        (state.userPresets[scope] ||= {})[name] = JSON.parse(JSON.stringify(scope === 'chain' ? state.chain : state.chain[scope]));
        return ok(list(scope));
      },
      loadPreset: (scope, name) => {
        const saved = (state.userPresets[scope] || {})[name] || (scope !== 'chain' && (modulePresets[scope] || {})[name]);
        if (scope === 'chain') { solo.eq = null; solo.mb = null; }
        if (saved) {
          if (scope === 'chain') state.chain = JSON.parse(JSON.stringify(saved));
          else Object.assign(state.chain[scope], JSON.parse(JSON.stringify(saved)), { enabled: true });
        } else if (scope === 'chain' && SCHEMA.chainPresets.some((p) => p.name === name)) {
          state.chain = copy(SCHEMA.chainPresets.find((p) => p.name === name).chain);
          settings.chainPreset = name;
        } else {
          return Promise.reject('Нет пресета «' + name + '»');
        }
        fire('state', state.chain);
        return ok(state.chain);
      },
      setAppSettings: (autostart, startMinimized, hotkeys) => { Object.assign(settings, { autostart, startMinimized, hotkeys }); return ok(); },
      finishSetup: () => { settings.setupDone = true; return ok(); },
      // The preview has no file system: export only reports where the real app would put the file.
      exportPresets: (current) => {
        const own = Object.values(state.userPresets).reduce((n, s) => n + Object.keys(s).length, 0);
        if (!current && !own) return Promise.reject('Своих пресетов пока нет — сначала сохрани хотя бы один');
        return ok('C:\\Users\\you\\Downloads\\VoiceChain — ' + (current || 'мои пресеты') + '.vcpreset.json');
      },
      importPresets: (text) => {
        let raw; try { raw = JSON.parse(text); } catch { return Promise.reject('Это не файл пресетов VoiceChain: внутри не JSON'); }
        const list = Array.isArray(raw.presets) ? raw.presets : raw.values ? [raw] : null;
        if (!list) return Promise.reject('Это не файл пресетов VoiceChain');
        const rep = { added: [], same: 0, rejected: [], scopes: [] };
        list.forEach((e) => {
          const scope = e.scope || 'chain';
          if (!e.name || !e.values || (scope !== 'chain' && !SCHEMA.modulePresets[scope] && !(scope in state.chain))) { rep.rejected.push('«' + (e.name || '?') + '»: повреждён'); return; }
          const bag = (state.userPresets[scope] ||= {});
          let name = e.name, i = 2;
          while (bag[name]) name = e.name + ' ' + i++;
          bag[name] = copy(e.values); rep.added.push(name);
          if (!rep.scopes.includes(scope)) rep.scopes.push(scope);
        });
        return ok(rep);
      },
      onMeters: on('meters'),
      onEngine: on('engine'),
      onControls: on('controls'),
      onState: on('state'),
      onDevices: on('devices'),
    };
  }
})();
