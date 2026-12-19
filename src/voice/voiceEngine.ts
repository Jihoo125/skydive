import { api, formatError } from "@/api/tauri";
import type { VoiceSettings } from "@/types";

export interface AudioInputDevice {
  deviceId: string;
  label: string;
}

export type VoiceState = "idle" | "listening" | "transcribing" | "speaking";

interface SpeechRecognitionInstance {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((ev: { results: ArrayLike<{ isFinal: boolean; 0: { transcript: string } }> }) => void) | null;
  onerror: ((ev: { error: string }) => void) | null;
  onend: (() => void) | null;
  start: () => void;
  stop: () => void;
  abort: () => void;
}

function getSpeechRecognitionCtor(): (new () => SpeechRecognitionInstance) | null {
  const w = window as unknown as Record<string, unknown>;
  const ctor = w.SpeechRecognition ?? w.webkitSpeechRecognition;
  return typeof ctor === "function" ? (ctor as new () => SpeechRecognitionInstance) : null;
}

/** Encodes mono Float32 PCM chunks into a standard 16-bit WAV Uint8Array. */
export function encodeWavPcm16(chunks: Float32Array[], sampleRate: number): Uint8Array {
  const totalSamples = chunks.reduce((acc, c) => acc + c.length, 0);
  const buffer = new ArrayBuffer(44 + totalSamples * 2);
  const view = new DataView(buffer);

  const writeStr = (offset: number, s: string) => {
    for (let i = 0; i < s.length; i++) {
      view.setUint8(offset + i, s.charCodeAt(i));
    }
  };

  writeStr(0, "RIFF");
  view.setUint32(4, 36 + totalSamples * 2, true);
  writeStr(8, "WAVE");
  writeStr(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  writeStr(36, "data");
  view.setUint32(40, totalSamples * 2, true);

  let offset = 44;
  for (const chunk of chunks) {
    for (let i = 0; i < chunk.length; i++) {
      const clamped = Math.max(-1, Math.min(1, chunk[i]));
      view.setInt16(offset, clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff, true);
      offset += 2;
    }
  }

  return new Uint8Array(buffer);
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = "";
  const chunkSize = 0x8000;
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

export async function listMicrophones(): Promise<AudioInputDevice[]> {
  if (!navigator.mediaDevices?.enumerateDevices) return [];
  try {
    const devices = await navigator.mediaDevices.enumerateDevices();
    return devices
      .filter((d) => d.kind === "audioinput")
      .map((d, idx) => ({
        deviceId: d.deviceId,
        label: d.label || `Microphone ${idx + 1}`,
      }));
  } catch {
    return [];
  }
}

export interface VoiceCallbacks {
  onStateChange: (state: VoiceState) => void;
  onLevelChange: (level: number) => void;
  onInterimText: (text: string) => void;
  onFinalTranscript: (text: string) => void;
  onError: (message: string) => void;
}

/**
 * Modular voice controller supporting Push-to-Talk, Voice Activity Detection (VAD),
 * Browser Speech API, custom OpenAI-compatible STT/TTS endpoints, Windows TTS, and immediate interruption.
 */
export class VoiceController {
  private callbacks: VoiceCallbacks;
  private state: VoiceState = "idle";
  private recognition: SpeechRecognitionInstance | null = null;
  private mediaStream: MediaStream | null = null;
  private audioCtx: AudioContext | null = null;
  private processorNode: ScriptProcessorNode | null = null;
  private pcmChunks: Float32Array[] = [];
  private sampleRate = 16000;
  private rafId: number | null = null;
  private vadSpeechDetected = false;
  private vadLastSpeechAt = 0;
  private activeAudioEl: HTMLAudioElement | null = null;
  private aborted = false;

  constructor(callbacks: VoiceCallbacks) {
    this.callbacks = callbacks;
  }

  private setState(next: VoiceState) {
    this.state = next;
    this.callbacks.onStateChange(next);
  }

  public getState(): VoiceState {
    return this.state;
  }

  public async startListening(settings: VoiceSettings): Promise<void> {
    if (!settings.enabled) {
      this.callbacks.onError("Voice interaction is disabled in Settings > Voice.");
      return;
    }
    this.interrupt();
    this.aborted = false;

    if (settings.stt_provider === "browser_speech") {
      const Ctor = getSpeechRecognitionCtor();
      if (!Ctor) {
        this.callbacks.onError(
          "Web Speech Recognition is unavailable in this WebView. Switch STT provider to Custom Endpoint (e.g. local Whisper server) in Settings > Voice."
        );
        return;
      }

      const rec = new Ctor();
      rec.lang = settings.stt_language || "en-US";
      rec.interimResults = true;
      rec.continuous = settings.input_mode === "push_to_talk";

      let latestFinal = "";
      rec.onresult = (ev) => {
        let interim = "";
        for (let i = 0; i < ev.results.length; i++) {
          const r = ev.results[i];
          if (r.isFinal) {
            latestFinal += (latestFinal ? " " : "") + r[0].transcript.trim();
          } else {
            interim += r[0].transcript;
          }
        }
        this.callbacks.onInterimText((latestFinal + " " + interim).trim());
      };

      rec.onerror = (ev) => {
        if (!this.aborted && ev.error !== "aborted" && ev.error !== "no-speech") {
          this.callbacks.onError(`Speech recognition error: ${ev.error}`);
        }
        this.cleanupCapture();
        this.setState("idle");
      };

      rec.onend = () => {
        const text = latestFinal.trim();
        this.recognition = null;
        this.cleanupCapture();
        this.setState("idle");
        if (!this.aborted && text) {
          this.callbacks.onFinalTranscript(text);
        }
      };

      this.recognition = rec;
      this.setState("listening");
      try {
        rec.start();
        // Start optional mic level meter alongside browser speech
        void this.startMicLevelOnly(settings);
      } catch (err) {
        this.callbacks.onError(`Failed to start speech recognition: ${formatError(err)}`);
        this.setState("idle");
      }
      return;
    }

    // Custom OpenAI-compatible STT endpoint: record real PCM WAV audio + VAD monitoring
    await this.startPcmRecording(settings);
  }

  private async startMicLevelOnly(settings: VoiceSettings): Promise<void> {
    if (!navigator.mediaDevices?.getUserMedia) return;
    try {
      const audioConstraint: MediaTrackConstraints | boolean = settings.microphone_device_id
        ? { deviceId: { exact: settings.microphone_device_id } }
        : true;
      const stream = await navigator.mediaDevices.getUserMedia({ audio: audioConstraint });
      if (this.aborted || this.state !== "listening") {
        stream.getTracks().forEach((t) => t.stop());
        return;
      }
      this.mediaStream = stream;
      const ctx = new AudioContext();
      this.audioCtx = ctx;
      const src = ctx.createMediaStreamSource(stream);
      const analyser = ctx.createAnalyser();
      analyser.fftSize = 256;
      src.connect(analyser);
      const data = new Float32Array(analyser.fftSize);
      const tick = () => {
        if (this.state !== "listening" || this.aborted) return;
        analyser.getFloatTimeDomainData(data);
        let sum = 0;
        for (let i = 0; i < data.length; i++) sum += data[i] * data[i];
        const rms = Math.sqrt(sum / data.length);
        this.callbacks.onLevelChange(Math.min(1, rms * 5));
        this.rafId = requestAnimationFrame(tick);
      };
      this.rafId = requestAnimationFrame(tick);
    } catch {
      // Non-fatal: SpeechRecognition may still work without visual meter
    }
  }

  private async startPcmRecording(settings: VoiceSettings): Promise<void> {
    if (!navigator.mediaDevices?.getUserMedia) {
      this.callbacks.onError("Microphone capture API is unavailable in this environment.");
      return;
    }
    try {
      const audioConstraint: MediaTrackConstraints | boolean = settings.microphone_device_id
        ? { deviceId: { exact: settings.microphone_device_id } }
        : true;
      const stream = await navigator.mediaDevices.getUserMedia({ audio: audioConstraint });
      this.mediaStream = stream;

      const ctx = new AudioContext();
      this.audioCtx = ctx;
      this.sampleRate = ctx.sampleRate;
      this.pcmChunks = [];
      this.vadSpeechDetected = false;
      this.vadLastSpeechAt = Date.now();

      const source = ctx.createMediaStreamSource(stream);
      const processor = ctx.createScriptProcessor(4096, 1, 1);
      this.processorNode = processor;

      processor.onaudioprocess = (ev) => {
        if (this.state !== "listening" || this.aborted) return;
        const input = ev.inputBuffer.getChannelData(0);
        this.pcmChunks.push(new Float32Array(input));

        let sum = 0;
        for (let i = 0; i < input.length; i++) sum += input[i] * input[i];
        const rms = Math.sqrt(sum / input.length);
        this.callbacks.onLevelChange(Math.min(1, rms * 5));

        if (settings.input_mode === "vad") {
          const now = Date.now();
          if (rms >= settings.vad_threshold) {
            this.vadSpeechDetected = true;
            this.vadLastSpeechAt = now;
          } else if (
            this.vadSpeechDetected &&
            now - this.vadLastSpeechAt >= settings.vad_silence_ms
          ) {
            void this.stopAndTranscribe();
          }
        }
      };

      source.connect(processor);
      processor.connect(ctx.destination);
      this.setState("listening");
    } catch (err) {
      this.callbacks.onError(`Could not access microphone: ${formatError(err)}`);
      this.cleanupCapture();
      this.setState("idle");
    }
  }

  public async stopAndTranscribe(): Promise<void> {
    if (this.state !== "listening") return;

    if (this.recognition) {
      try {
        this.recognition.stop();
      } catch {
        // ignore
      }
      return;
    }

    const chunks = this.pcmChunks;
    const rate = this.sampleRate;
    this.cleanupCapture();

    if (this.aborted || chunks.length === 0) {
      this.setState("idle");
      return;
    }

    this.setState("transcribing");
    try {
      const wavBytes = encodeWavPcm16(chunks, rate);
      const b64 = bytesToBase64(wavBytes);
      const res = await api.transcribeVoice(b64, "audio/wav");
      if (!this.aborted && res.text.trim()) {
        this.callbacks.onFinalTranscript(res.text.trim());
      }
    } catch (err) {
      if (!this.aborted) {
        this.callbacks.onError(`Transcription failed: ${formatError(err)}`);
      }
    } finally {
      if (this.getState() === "transcribing") {
        this.setState("idle");
      }
    }
  }

  public async speak(text: string, settings: VoiceSettings): Promise<void> {
    if (!settings.enabled || !settings.tts_enabled || !text.trim()) return;
    this.stopSpeaking();
    this.aborted = false;

    if (settings.tts_provider === "custom_endpoint" && settings.tts_base_url.trim()) {
      this.setState("speaking");
      try {
        const synth = await api.synthesizeVoice(text);
        if (this.aborted) return;
        const audio = new Audio(`data:${synth.mime_type};base64,${synth.audio_base64}`);
        this.activeAudioEl = audio;
        audio.onended = () => {
          this.activeAudioEl = null;
          if (this.state === "speaking") this.setState("idle");
        };
        audio.onerror = () => {
          this.activeAudioEl = null;
          if (this.state === "speaking") this.setState("idle");
        };
        await audio.play();
      } catch (err) {
        if (!this.aborted) {
          this.callbacks.onError(`TTS playback failed: ${formatError(err)}`);
        }
        this.setState("idle");
      }
      return;
    }

    // Native Windows SpeechSynthesis via WebView2
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      window.speechSynthesis.cancel();
      const utter = new SpeechSynthesisUtterance(text);
      utter.rate = Math.max(0.5, Math.min(2.0, settings.tts_rate || 1.0));
      utter.lang = settings.stt_language || "en-US";
      if (settings.tts_voice) {
        const voices = window.speechSynthesis.getVoices();
        const match = voices.find((v) => v.name === settings.tts_voice);
        if (match) utter.voice = match;
      }
      utter.onstart = () => this.setState("speaking");
      utter.onend = () => {
        if (this.state === "speaking") this.setState("idle");
      };
      utter.onerror = () => {
        if (this.state === "speaking") this.setState("idle");
      };
      window.speechSynthesis.speak(utter);
    }
  }

  public stopSpeaking(): void {
    if (this.activeAudioEl) {
      this.activeAudioEl.pause();
      this.activeAudioEl.src = "";
      this.activeAudioEl = null;
    }
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      window.speechSynthesis.cancel();
    }
    if (this.state === "speaking") {
      this.setState("idle");
    }
  }

  /** Immediately interrupts recording, in-flight STT/TTS requests, and speech playback. */
  public interrupt(): void {
    this.aborted = true;
    if (this.recognition) {
      try {
        this.recognition.abort();
      } catch {
        // ignore
      }
      this.recognition = null;
    }
    this.cleanupCapture();
    this.stopSpeaking();
    this.callbacks.onInterimText("");
    this.callbacks.onLevelChange(0);
    this.setState("idle");
    void api.interruptVoice().catch(() => {});
  }

  private cleanupCapture(): void {
    if (this.rafId !== null) {
      cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    if (this.processorNode) {
      try {
        this.processorNode.disconnect();
      } catch {
        // ignore
      }
      this.processorNode = null;
    }
    if (this.audioCtx) {
      void this.audioCtx.close().catch(() => {});
      this.audioCtx = null;
    }
    if (this.mediaStream) {
      this.mediaStream.getTracks().forEach((t) => t.stop());
      this.mediaStream = null;
    }
    this.pcmChunks = [];
    this.callbacks.onLevelChange(0);
  }
}
