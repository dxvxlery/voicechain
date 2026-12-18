# Consumer real-time "one-click" neural voice processing on Windows (NVIDIA Broadcast, Krisp, SteelSeries Sonar, Elgato Wave Link, Razer, Discord)

Research date: 2026-12-16. Source quality legend: **[vendor]** = official vendor page/docs; **[review]** = press review; **[anecdotal]** = user forum / community post; **[3rd-party blog]** = competitor/affiliate blog (low trust). Anything without a citation is in Inferences or Gaps and is explicitly unverified.

Method limits: ~17 tool calls. Several primary pages returned HTTP 403/404 (support.discord.com articles, help.elgato.com Voice Focus article, docs.nvidia.com Maxine Studio Voice page), so some details come from search snippets of those pages rather than full reads. Those items are marked.

---

## 1. Algorithm, sample rate / bandwidth (full-band 48 kHz vs 16 kHz), latency, CPU/GPU cost

### Takeaway
Every product here uses a neural (DNN) suppressor for the "noise removal" core and classic DSP (gate, compressor, EQ, limiter) around it. Krisp publishes **15 ms algorithmic latency at 16 kHz** for its current SDK models, so Krisp-based paths (Discord, Krisp app) are likely band-limited to about 8 kHz. NVIDIA's Maxine SDK offers both 16 kHz and 48 kHz configurations. The consumer vendors (NVIDIA Broadcast, Sonar ClearCast, Wave Link Voice Focus, Discord) publish **no latency figures and no model sample rate** for the consumer apps.

### Cited Findings

**NVIDIA Broadcast (current version 2.3.0; release notes give no dates)**
- Audio effects: Noise Removal, which can also be applied to incoming (speaker) audio; Room Echo Removal, which "uses AI to reduce echo and reverb"; Studio Voice, an "AI equalizer to spectrally enhance your voice, as if recorded in a high-end studio". [vendor] — [NVIDIA Broadcast FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq)
- Hardware: GPU-only. Minimum GeForce RTX 2060 / Quadro RTX 3000 / TITAN RTX; Studio Voice requires RTX 3060 or higher. Windows driver 572.61+. [vendor] — [NVIDIA Broadcast FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq)
- Studio Voice GPU requirements changed over time and regional pages conflict. 2.0.0 (beta) recommended RTX 4080/5080+. 2.0.2 extended it to RTX 5070. In 2.2.0 it came out of beta with "improved performance and sound quality" and runs on RTX 3060 desktop+. Some regional FAQs still say 4080/5070+. [vendor] — [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/); [FAQ en-au](https://www.nvidia.com/en-au/geforce/broadcasting/broadcast-app/faq/)
- Studio Voice "uses a larger portion of your GPU". NVIDIA does not recommend it while gaming; it is intended for streaming, conferencing and content creation. Studio Voice cannot be combined with mic background noise reduction (per search snippet of the FAQ). [vendor] — [NVIDIA Broadcast FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq)
- The only performance figure NVIDIA gives is a generic "within 5% and 10% on a GeForce RTX 5090" for effects. It is not audio-specific. Combining effects increases load. [vendor] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq)
- Underlying SDK (Maxine AFX): Studio Voice input "16kHz or 48kHz sampling rate required". There is a High Quality variant for offline use (6-second chunks per inference) and a **Low Latency variant with 16k and 48k configurations**. [vendor, via search snippet] — [build.nvidia.com Studio Voice model card](https://build.nvidia.com/nvidia/studiovoice/modelcard); [Maxine AFX SDK user guide PDF](https://docs.nvidia.com/maxine/afx/3.0.0/nvidia-afx-sdk-user-guide.pdf)
- No latency number and no sample rate are stated anywhere in the consumer FAQ or release notes (checked both). [vendor] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq); [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/)
- History: 1.0 shipped "3x the noise profiles of the beta and 60% higher performance". 1.2 added Room Echo Removal (beta) and pet noises. 1.3 improved removal "with enhanced support for emotive speech" and cut VRAM by about 40% when audio and video effects run together. [vendor] — [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/); [1.3 news post](https://www.nvidia.com/en-us/geforce/news/sept-2021-nvidia-broadcast-update/)

**Krisp (desktop app and SDK)**
- Current SDK voice-isolation model `krisp-viva-tel-lite-v1` (Nov 2025): "15 ms algorithmic latency", "processes audio at 16 kHz bandwidth", runs efficiently on CPU. It removes background noise **and background voices**, identifying the primary speaker by speaker-to-mic proximity cues. It is robust to narrow-band, codec (G.711/G.722/G.729/Opus) and Bluetooth degradation. [vendor] — [Krisp blog: small voice isolation model](https://krisp.ai/blog/small-voice-isolation-model/)
- Krisp's VIVA page lists 15 ms latency, CPU, and 16 kHz for the "lite" tier (search snippet). [vendor] — [Krisp VIVA](https://krisp.ai/developers/viva/)
- Third-party latency figures are higher: about 25 ms at 16 kHz [3rd-party blog] — [Forasoft comparison](https://www.forasoft.com/learn/ai-for-video-engineering/articles-ai/real-time-noise-suppression-krisp-rnnoise-deepfilternet); "~20ms" added to the pipeline [3rd-party changelog] — [Voiceflow changelog](https://docs.voiceflow.com/changelog/voice-updates-api-content-types); 20–40 ms [3rd-party blog, competitor] — [VoxBooster](https://voxbooster.com/blog/best-krisp-alternative-2026)
- No Krisp document found stating the **desktop app's** model sample rate or any 32/48 kHz full-band model.

**SteelSeries Sonar (GG) — ClearCast AI**
- ClearCast AI noise cancellation uses "special AI algorithms" to drastically reduce sounds other than voice, such as keyboard clicks and fans. It runs **CPU-only** ("does not use the GPU", "CPU-based to prevent frame drops"). It works with any USB or analog mic. [vendor] — [SteelSeries blog](https://steelseries.com/en-hr/blog/how-to-eliminate-noise-from-microphone-communication-869); [Sonar for streamers](https://steelseries.com/gg/sonar-for-streamers)
- No latency or sample-rate figures are published (none found on the vendor pages or in reviews).

**Elgato Wave Link 3.0 — Voice Focus, Clipguard**
- Voice Focus: "AI-powered noise and echo reduction" built with **ai-coustics**. Elgato says the models "reconstruct missing vocal frequencies" rather than gate, and that processing is fully local. [vendor] — [Wave Link 3.0 overview](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/); [Voice Focus marketplace page](https://www.elgato.com/ca/en/explorer/products/marketplace/voice-focus-make-any-microphone-sound-studio-ready/)
- Wave Link 3.0 engine: "Sample rate: 48KHz", 24-bit, stereo. Effects (VST3 on Windows, no ASIO) "may add additional latency". No figure is given for Voice Focus. [vendor] — [Wave Link 3.0 overview](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/)
- Clipguard is not neural. On Wave:3 it "reduces loud transients to help prevent distortion". Clipguard 2.0 uses stacked ADCs at multiple gain stages with 32-bit float processing (hardware). Wave FX DSP (low-cut, expander, Voice Tune, compressor, EQ) runs on the device chip with "zero latency" monitoring. [vendor] — [What is Wave FX](https://www.elgato.com/us/en/explorer/products/wave/what-is-elgato-wave-fx/); [Wave Link 3.0 overview](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/)
- Standalone Voice Focus VST3/AU plugin: $49.99 lifetime. It is free inside Wave Link for supported devices. Device support conflicts: one help article limits it to Elgato mics or XLR via Wave XLR/XLR Dock, not third-party USB mics (search snippet, page 403). [vendor] — [Help: Wave Link Voice Focus](https://help.elgato.com/hc/en-us/articles/31577824956433-Wave-Link-Voice-Focus); [Marketplace](https://www.elgato.com/ca/en/explorer/products/marketplace/voice-focus-make-any-microphone-sound-studio-ready/)

**Razer**
- Seiren V3 Pro: Synapse runs a guided tuning step that records a short voice sample plus a room-noise sample, then **recommends gain, EQ and background-noise-removal settings**. Seiren V3 Chroma 32-bit DSP does on-device noise reduction, auto-EQ, compression and limiting. [review/vendor] — [Windows Central V3 Pro review](https://windowscentral.com/accessories/microphones/razer-seiren-v3-pro-review-2026); [Razer Seiren V3 Chroma 32-bit DSP](https://www.razer.com/mena-en/streaming-microphones/razer-seiren-v3-chroma-32-bit-dsp)
- Synapse has a "VOICE CLARITY" mic option on Windows 10 64-bit+. [vendor] — [Razer THX Spatial Audio page](https://razer.com/thx-spatial-audio)
- No published algorithm, latency or sample-rate details were found. Nothing was found on Nahimic voice features.

**Discord**
- Uses Krisp noise suppression locally. Krisp **"automatically turns off when device CPU usage is really high"** (Discord support, via search snippet; page 403). [vendor] — [Discord: What is Krisp?](https://support.discord.com/hc/en-us/articles/360040843952)
- Voice Processing settings include noise suppression (Krisp / Standard / None, per guides), an Echo Cancellation toggle and an Automatic Gain Control toggle. Enabling Krisp disables the separate "Noise Reduction" option. [review/3rd-party] — [TechRadar](https://techradar.com/computing/windows/how-to-improve-your-discord-audio-quality); [Technipages](https://www.technipages.com/discord-krisp-noise-suppression)
- Codec is Opus. Channel bitrate is 8–96 kbps for everyone (default 64 kbps), and boosted servers unlock up to 384 kbps. [review] — [How-To Geek](https://www.howtogeek.com/714745/how-to-adjust-the-audio-bitrate-on-discord/); [Discord Audio Bitrate FAQ](https://support.discord.com/hc/en-us/articles/11635925354775-Audio-Bitrate-FAQ)

### Inferences
- If Discord and the Krisp app use the same 16 kHz-family Krisp models that Krisp documents for its SDK, the processed voice contains nothing above about 8 kHz. That would remove sibilance and "air" even though Discord then encodes at 48 kHz Opus. This is an inference: neither Discord nor Krisp states the desktop-integration model rate.
- NVIDIA's SDK offers a 48 kHz low-latency path, so it is plausible that Broadcast runs full-band. The consumer app does not confirm this. (My unverified recollection is that RTX Voice / Broadcast exposes 48 kHz devices and that the AFX denoiser uses 10 ms frames. Verify before quoting.)
- Wave Link 3.0 runs a 48 kHz engine and ai-coustics markets "reconstructing" frequencies. That suggests full-band output, possibly with generative bandwidth extension, but the model's internal rate is unpublished.
- CPU vs GPU split: NVIDIA is GPU-only and needs RTX. Krisp, Sonar and Discord are CPU. Wave Link runs on CPU, presumably (it supports macOS and any PC); the requirement is unstated. A small app that targets any PC should stay on CPU.

### Gaps
- No published end-to-end latency (ms) for NVIDIA Broadcast, Sonar ClearCast, Wave Link Voice Focus, Discord Krisp, or the Krisp desktop app.
- Whether Discord's in-app Krisp uses a 16 kHz or a wider-band model is undocumented in the sources reachable.
- CPU percentage figures for Krisp, Sonar or Voice Focus: none found.
- Maxine AFX denoiser frame size and latency: the doc page returned 404; only the Studio Voice 16k/48k facts were confirmed via snippet.

---

## 2. User controls, presets, and how the user hears the processed result (monitoring / test)

### Takeaway
The common pattern is a per-effect on/off toggle plus one strength slider (NVIDIA, Sonar), or a 3-step level (Sonar: Minimal / Medium / Maximum). Tonal "profiles" sit on top, such as NVIDIA Studio Voice's Default / Bright / Full / Warm. Self-monitoring exists as a meter/waveform (NVIDIA), as zero-latency hardware monitoring plus a separate personal mix (Elgato), or as separate monitor/stream submixes (Sonar). Razer goes furthest toward auto-setup with a guided voice-plus-room-noise sample that recommends settings.

### Cited Findings
- NVIDIA: 2.0.1 restored **strength sliders** for Background Noise Removal and Room Echo Removal. 2.0.0 added a **mic output meter and waveform** for testing. Studio Voice has four mic profiles: Default (no coloration), Bright, Full and Warm (2.3.0). A File Processor mode applies effects offline to mp3/m4a/wav files (up to 2 channels) but cannot run at the same time as live processing. Effects can be toggled with keyboard shortcuts and Stream Deck, and an MCP server lets agents toggle effects. [vendor] — [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/); [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq)
- NVIDIA (RTX Voice guide): it recommends testing by toggling the effect on and off, and notes the effect cannot show a difference if the source has no noise. [vendor] — [RTX Voice setup guide](https://nvidia.com/en-us/geforce/guides/nvidia-rtx-voice-setup-guide)
- Sonar: ClearCast strength is **Minimal / Medium / Maximum**, paired with a **noise gate**, a compressor, and a parametric mic EQ (comparison table appears to say 10 bands; the table was garbled). Many EQ presets can be customised later. The filter can also be applied to incoming teammate chat. [vendor] — [SteelSeries blog](https://steelseries.com/en-hr/blog/how-to-eliminate-noise-from-microphone-communication-869); [Sonar for streamers](https://steelseries.com/gg/sonar-for-streamers)
- Sonar monitoring: **submixing** sends one mix to viewers and a separate mix to your headphones, with separate volumes. [vendor] — [Sonar for streamers](https://steelseries.com/gg/sonar-for-streamers)
- Elgato Wave Link 3.0: zero-delay hardware monitoring ("plays your voice back through your headphones with zero delay") with a Mic/PC mix slider. It has up to 5 mixes (defaults Personal, Chat, Stream) and unlimited VST3 effects per input. Wave Next devices replace manual gain setting with an **Auto Gain Wizard**. [vendor] — [Wave Link 3.0 overview](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/)
- Razer Seiren V3 Pro: a guided tuning step records a voice sample and a room-noise sample, then recommends gain, EQ and noise-removal settings. [review] — [Windows Central](https://windowscentral.com/accessories/microphones/razer-seiren-v3-pro-review-2026)
- Discord: settings are toggles only (noise suppression mode, echo cancellation, AGC). The only knob is channel bitrate. [review] — [TechRadar](https://techradar.com/computing/windows/how-to-improve-your-discord-audio-quality)

### Inferences
- NVIDIA's hardware monitoring is not described. Elgato's zero-latency monitor is the raw mic signal from the hardware, so what the user hears in their headphones is not the neural-processed voice. Hearing the AI result requires software monitoring with added latency.
- None of the vendors documents a "record 5 s, then play back raw vs processed" A/B test in the sources found. NVIDIA's waveform/meter plus on/off toggle is the closest equivalent.

### Gaps
- Whether NVIDIA Broadcast offers a "listen to processed mic" monitor toggle: not found in the FAQ or release notes.
- Krisp desktop app controls, beyond the reported virtual mic/speaker selection, could not be confirmed from a primary source (no fetch succeeded). Krisp's current app also includes meeting notes and transcription, per a G2 review snippet — [G2](https://www.g2.com/survey_responses/krisp-review-7382353).

---

## 3. How audio reaches Discord/OBS (virtual devices, driver type)

### Takeaway
All of the desktop apps install their **own virtual audio driver** that exposes virtual Windows endpoints. None of them relies on VB-Cable. NVIDIA, Krisp and Sonar expose a virtual mic (plus a virtual speaker for incoming audio). Wave Link and Sonar expose several channels and mixes for streaming. Every vendor tells users to turn off duplicate processing (Discord noise suppression, Windows enhancements).

### Cited Findings
- NVIDIA Broadcast "works by creating a virtual Windows camera, microphone, or speaker". You select "the NVIDIA Broadcast device" in the chat app and should turn off similar built-in features so the effect isn't applied twice. 1.3.5 fixed audio loops that silenced the mic or speakers. [vendor] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq); [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/)
- Krisp: installation creates a virtual microphone and speaker. The physical devices are chosen inside Krisp, and "Krisp Microphone" appears in Windows Sound settings. Third-party guidance says to disable Discord's built-in Krisp to avoid double processing. [3rd-party blog] — [VoxBooster Krisp guide](https://voxbooster.com/blog/voice-changer-krisp-ai-integration)
- Sonar: "Sonar Stream" is set as the single source in streaming software. There are four streams (game, chat, aux, media) and separate monitor/stream submixes. Windows 10 RS5+. [vendor] — [Sonar for streamers](https://steelseries.com/gg/sonar-for-streamers)
- Elgato Wave Link 3.0 installs the **Wave Link Audio Driver** on first launch, which is "required for Wave Link's virtual audio channels to appear as inputs and outputs in other apps". Virtual Channels "work as they did in Wave Link 2.0". Elgato advises turning off Windows audio enhancements (APO), which "run on top of Wave Link's own audio processing" and can cause "compressed, stuttery, or distorted sound", and turning off Discord/Teams noise suppression when using Voice Focus. [vendor] — [Wave Link 3.0 overview](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/); [Help: Voice Focus (snippet)](https://help.elgato.com/hc/en-us/articles/31577824956433-Wave-Link-Voice-Focus)
- Razer: user reports say Windows-level "Voice Clarity" and Synapse enhancements interact. One user found suppression still applied with all Synapse settings off and traced it to Windows settings. [anecdotal] — [Razer Insider: BlackShark V3](https://insider.razer.com/razer-support-45/blackshark-v3-sound-mic-enhancements-only-applied-while-actively-selected-85846); [Razer Insider: suppression despite toggles off](https://insider.razer.com/razer-support-45/mic-has-noise-surpression-despite-all-settings-toggled-off-30383)

### Inferences
- These vendors use kernel-mode virtual audio drivers (WDM/AVStream style) rather than Windows APOs. That avoids APO-signing constraints and works regardless of the physical device. Razer and Windows Voice Clarity are the APO-style exception. This is inference from "virtual device" descriptions; the driver model is not documented.
- My unverified recollection of the endpoint names: "Microphone (NVIDIA Broadcast)" / "Speakers (NVIDIA Broadcast)"; "SteelSeries Sonar - Microphone / Gaming / Chat / Media / Aux / Stream"; Wave Link 2.x "Wave Link Stream", "Wave Link Monitor", "Wave Link MicrophoneFX". Not confirmed by any source fetched; verify before use.
- The repeated "disable duplicate processing" advice across NVIDIA, Elgato and Krisp guides shows that stacked suppressors (app + Discord + Windows Voice Clarity) are a common real-world failure mode. A small app could detect and warn about it.

### Gaps
- Exact Windows endpoint names for each product could not be confirmed from fetched primary sources.
- Whether any of them registers an APO on the physical device in addition to the virtual device: not found.

---

## 4. Most common criticisms of voice quality

### Takeaway
The recurring complaints are: (a) speech gated or cut, especially word endings, long monologues, laughter and shouting; (b) robotic or "half-muted" distortion; (c) quality loss when suppressors are stacked; (d) performance cost (Krisp turning itself off under CPU load, Studio Voice too heavy for gaming). Press reviews of ClearCast and Seiren V3 Pro are mostly positive, with no specific artifacts named.

### Cited Findings
- Discord/Krisp: users report a voice that is robotic or not heard at all; friends say the voice cuts out; and suppression treats long continuous speech as noise, so a user reading long text has to pause and restart. [anecdotal] — [Discord community: Krisp Sound Issue](https://support.discord.com/hc/it/community/posts/1500000079661-Krisp-Sound-Issue); [Krisp cuts out my voice](https://support.discord.com/hc/tr/community/posts/360052542413-Krisp-Noise-suppression-cuts-out-my-voice)
- Discord: "Krisp mutes or distorts laughter and loud speech". Another thread reports "half-muting" that makes speech distorted and unintelligible. [anecdotal] — [Discord community post](https://support.discord.com/hc/ko/community/posts/4512358848791-Krisp-mutes-or-distorts-laughter-and-loud-speech)
- Discord: "sometimes cuts off the last words of a sentence". The user says it started with Krisp but persisted after turning it off, which points to a gate or VAD rather than only the neural suppressor. [anecdotal] — [Discord community post](https://support.discord.com/hc/it/community/posts/360061584412-Discord-sometimes-cuts-off-the-last-words-of-a-sentence)
- Discord's own docs: Krisp disables itself under high CPU load (search snippet). [vendor] — [Discord: What is Krisp?](https://support.discord.com/hc/en-us/articles/360040843952)
- NVIDIA acknowledged that noise removal "could also affect speech". 1.3 added training profiles to preserve speech and "enhanced support for emotive speech, such as shouting". 1.2 noted that when audio effects are combined, "noise removal loses some effectiveness". [vendor] — [1.3 news](https://www.nvidia.com/en-us/geforce/news/sept-2021-nvidia-broadcast-update/); [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/)
- NVIDIA Studio Voice is too GPU-heavy for gaming, by NVIDIA's own statement. [vendor] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq)
- Krisp app: G2 reviewers report choppy sound and latency, particularly on older devices (search snippet). [anecdotal] — [G2 Krisp reviews](https://g2.com/products/krisp/reviews?page=5)
- Elgato: stacking with Windows enhancements causes "compressed, stuttery, or distorted sound". [vendor] — [Wave Link 3.0 overview](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/)
- Sonar ClearCast: reviewers praise it, saying it separates voice from noise well without high settings. No specific artifacts are reported. [review] — [PC Gamer Alias review](https://www.pcgamer.com/steelseries-alias-microphone-review/); [Shacknews Alias Pro](https://shacknews.com/article/137472/steelseries-alias-pro-microphone-review-score?amphtml=1)
- Razer Seiren V3 Pro: the AI noise remover is called "brilliant", "silencing background hums and room reflections". [review] — [Windows Central](https://windowscentral.com/accessories/microphones/razer-seiren-v3-pro-review-2026)

### Inferences
- The Discord complaints (dropping quiet tails, laughter, long speech) match an aggressive mask or VAD with no "hold"/release smoothing. A suppressor with a minimum-gain floor (attenuation limit) and a release/hold time would mitigate these.
- "Muddy/dull" complaints about 16 kHz models were not found in the sources reached, though they are commonly discussed. Treat this as a hypothesis for listening tests, not a sourced fact.

### Gaps
- No Reddit threads were retrieved (search returned none). No measurement-based review (RTINGS, Sound On Sound) of Broadcast, Krisp, Sonar or Voice Focus quality was found.
- No sourced complaints specific to Wave Link Voice Focus artifacts on breaths or music were found.

---

## 5. Features that are easy wins for a small app

### Takeaway
From what the leaders ship, the cheap, high-value features are: one strength knob or 3-step level plus an attenuation floor; separate toggles for noise, echo/reverb, and background-voice removal; processing incoming audio too; a live meter/waveform plus raw/processed toggle; a guided "record voice + room noise → recommend settings" step; tonal profiles after denoise; detection of double processing; and auto-bypass under CPU pressure.

### Cited Findings
- Strength slider per effect (NVIDIA restored it after user demand in 2.0.1). Sonar uses Minimal/Medium/Maximum. [vendor] — [NVIDIA release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/); [SteelSeries blog](https://steelseries.com/en-hr/blog/how-to-eliminate-noise-from-microphone-communication-869)
- Echo/reverb removal as a separate effect: NVIDIA Room Echo Removal, Elgato Voice Focus ("noise and echo reduction"). [vendor] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq); [Wave Link 3.0](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/)
- Background-voice removal via proximity cues (Krisp VIVA). [vendor] — [Krisp blog](https://krisp.ai/blog/small-voice-isolation-model/)
- Denoising incoming chat as well as the mic (NVIDIA speaker effects, Sonar chat filter). [vendor] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq); [SteelSeries blog](https://steelseries.com/en-hr/blog/how-to-eliminate-noise-from-microphone-communication-869)
- Tonal presets after denoise (Studio Voice: Default/Bright/Full/Warm). [vendor] — [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/)
- Guided auto-setup from a voice sample plus a room-noise sample (Razer Seiren V3 Pro); Auto Gain Wizard (Elgato Wave Next). [review/vendor] — [Windows Central](https://windowscentral.com/accessories/microphones/razer-seiren-v3-pro-review-2026); [Wave Link 3.0](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/)
- Meter and waveform for self-check (NVIDIA 2.0.0). Offline file processing for A/B comparison (NVIDIA File Processor). [vendor] — [Release notes](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/release-notes/)
- Explicit "turn off duplicate processing" guidance (NVIDIA, Elgato, Krisp guides). Auto-disable under CPU load (Discord Krisp). [vendor/3rd-party] — [FAQ](https://www.nvidia.com/en-gb/geforce/broadcasting/broadcast-app/faq); [Wave Link 3.0](https://www.elgato.com/us/en/explorer/products/wave/wave-link-3-0-software-overview/); [Discord: What is Krisp?](https://support.discord.com/hc/en-us/articles/360040843952)
- Combining a neural suppressor with a classic gate and compressor (Sonar: ClearCast + noise gate + compressor + EQ). [vendor] — [Sonar for streamers](https://steelseries.com/gg/sonar-for-streamers)

### Inferences
- **Full-band as a differentiator:** if the mass-market Krisp path really runs at 16 kHz, a 48 kHz full-band suppressor (e.g., DeepFilterNet-class) is a direct, audible quality advantage on sibilants and "air". Marketing it needs an A/B demo.
- **Auto-strength:** none of the vendors documents an adaptive strength that follows the measured noise floor. Razer recommends settings once at setup; Sonar and NVIDIA are manual. A continuously adaptive strength (estimate SNR, raise attenuation only when noise is present) appears to be an unoccupied, low-cost feature. This is inference from the absence of documentation.
- **Anti-clipping of word endings:** an attenuation floor (for example, never more than -30 dB) plus a 100–200 ms hold/release on the mask or gate directly targets the top Discord complaint.
- **Duplicate-processing detector:** checking whether the Discord/Windows Voice Clarity/APO enhancements are on and warning the user follows from the repeated vendor guidance.
- **CPU-only design:** NVIDIA's RTX requirement excludes AMD, Intel and laptop users. CPU-only competitors (Krisp, Sonar) reach everyone, so a small app should target CPU with a fallback, not GPU.

### Gaps
- No vendor-published data on how users use the strength knob or presets (default levels, adoption).
- Whether Sonar's "Smart/Auto" settings include adaptive noise cancellation: not found in the fetched pages.
