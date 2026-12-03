import type { FileUIPart } from 'ai';
import {
  ArrowUp,
  Check,
  ChevronUp,
  Eye,
  ImagePlus,
  Loader2,
  Lock,
  Mic,
  RefreshCw,
  Settings2,
  Shield,
  ShieldCheck,
  Square,
  X,
  Zap,
} from 'lucide-react';
import {
  type ClipboardEvent,
  type DragEvent,
  type FormEvent,
  type KeyboardEvent,
  useEffect,
  useRef,
  useState,
} from 'react';
import { CONVERSATION_WIDTH_CLASS } from '../hooks/usePreferences';
import {
  type BotConfig,
  type ConversationWidthPreference,
  type ModelCapabilities,
  PERMISSION_PRESETS,
  type PermissionPreset,
  type SendShortcut,
} from '../types/config';
import {
  formatDuration,
  pickSupportedAudioMimeType,
  readImageFilesAsParts,
} from '../utils/media';

interface ChatComposerProps {
  input: string;
  attachedImages: FileUIPart[];
  onChange: (value: string) => void;
  onAddImages: (parts: FileUIPart[]) => void;
  onRemoveImage: (index: number) => void;
  onSubmit: () => void;
  onStop: () => void;
  status: 'submitted' | 'streaming' | 'ready' | 'error';
  config: BotConfig | null;
  availableModels: string[];
  modelCapabilities: Record<string, ModelCapabilities>;
  fetchingModels: boolean;
  conversationWidth: ConversationWidthPreference;
  sendShortcut: SendShortcut;
  permissionPreset: PermissionPreset;
  globalPermissionPreset: PermissionPreset;
  onFetchModels: () => void;
  onSelectModel: (model: string) => Promise<void>;
  onSelectPermissionPreset: (preset: PermissionPreset) => void;
  onOpenPermissionsSettings: () => void;
  onOpenModelSettings: () => void;
}

const PERMISSION_ICONS: Record<PermissionPreset, typeof Shield> = {
  request_review: Eye,
  default: Lock,
  auto: ShieldCheck,
  turbo: Zap,
};

export function ChatComposer({
  input,
  attachedImages,
  onChange,
  onAddImages,
  onRemoveImage,
  onSubmit,
  onStop,
  status,
  config,
  availableModels,
  modelCapabilities,
  fetchingModels,
  conversationWidth,
  sendShortcut,
  permissionPreset,
  globalPermissionPreset,
  onFetchModels,
  onSelectModel,
  onSelectPermissionPreset,
  onOpenPermissionsSettings,
  onOpenModelSettings,
}: ChatComposerProps) {
  const formRef = useRef<HTMLFormElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const pickerRef = useRef<HTMLDivElement>(null);
  const permRef = useRef<HTMLDivElement>(null);
  const latestInputRef = useRef(input);
  latestInputRef.current = input;

  const mediaRecorderRef = useRef<MediaRecorder | null>(null);
  const mediaStreamRef = useRef<MediaStream | null>(null);
  const audioChunksRef = useRef<Blob[]>([]);
  const timerRef = useRef<number | null>(null);

  const [pickerOpen, setPickerOpen] = useState(false);
  const [permOpen, setPermOpen] = useState(false);
  const [isDragging, setIsDragging] = useState(false);
  const [isRecording, setIsRecording] = useState(false);
  const [recordSeconds, setRecordSeconds] = useState(0);
  const [isTranscribing, setIsTranscribing] = useState(false);
  const [composerNotice, setComposerNotice] = useState<{
    message: string;
    showConfigure?: boolean;
  } | null>(null);

  const isBusy = status === 'submitted' || status === 'streaming';

  const primaryModelVision =
    Boolean(config?.primary_model_vision) ||
    Boolean(
      config?.openai_model &&
        modelCapabilities[config.openai_model]?.vision === true,
    );
  const dedicatedVisionModel = config?.vision_model?.trim() ?? '';
  const hasVisionTarget = Boolean(dedicatedVisionModel) || primaryModelVision;
  const imageBlocked = attachedImages.length > 0 && !hasVisionTarget;
  const voiceConfigured = Boolean(config?.voice_model?.trim());

  const canSubmit =
    !isBusy &&
    !isRecording &&
    !isTranscribing &&
    !imageBlocked &&
    (Boolean(input.trim()) || attachedImages.length > 0);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
  }, [input]);

  useEffect(() => {
    if (!pickerOpen && !permOpen) return;
    const onDocClick = (e: MouseEvent) => {
      if (pickerOpen && pickerRef.current && !pickerRef.current.contains(e.target as Node)) {
        setPickerOpen(false);
      }
      if (permOpen && permRef.current && !permRef.current.contains(e.target as Node)) {
        setPermOpen(false);
      }
    };
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        setPickerOpen(false);
        setPermOpen(false);
      }
    };
    document.addEventListener('mousedown', onDocClick);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDocClick);
      document.removeEventListener('keydown', onKey);
    };
  }, [pickerOpen, permOpen]);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearInterval(timerRef.current);
      }
      if (mediaRecorderRef.current && mediaRecorderRef.current.state !== 'inactive') {
        mediaRecorderRef.current.stop();
      }
      mediaStreamRef.current?.getTracks().forEach((t) => t.stop());
    };
  }, []);

  const stopRecordingResources = () => {
    if (timerRef.current !== null) {
      window.clearInterval(timerRef.current);
      timerRef.current = null;
    }
    mediaStreamRef.current?.getTracks().forEach((t) => t.stop());
    mediaStreamRef.current = null;
    mediaRecorderRef.current = null;
  };

  const transcribeBlob = async (blob: Blob, mimeType: string) => {
    setIsTranscribing(true);
    setComposerNotice(null);
    try {
      const formData = new FormData();
      const ext = mimeType.includes('mp4')
        ? 'm4a'
        : mimeType.includes('ogg')
          ? 'ogg'
          : 'webm';
      formData.append('file', blob, `recording.${ext}`);

      const res = await fetch('/api/audio/transcriptions', {
        method: 'POST',
        body: formData,
      });
      const textBody = await res.text();
      let data: { text?: string; error?: string } | null = null;
      try {
        data = JSON.parse(textBody) as { text?: string; error?: string };
      } catch {
        data = null;
      }

      if (!res.ok) {
        throw new Error(data?.error || `HTTP ${res.status}`);
      }
      const transcript = data?.text?.trim() ?? '';
      if (!transcript) {
        setComposerNotice({ message: 'No speech detected in the recording.' });
        return;
      }
      const current = latestInputRef.current;
      const merged = current.trim()
        ? `${current.trimEnd()} ${transcript}`
        : transcript;
      onChange(merged);
      window.requestAnimationFrame(() => textareaRef.current?.focus());
    } catch (err) {
      const msg = err instanceof Error ? err.message : 'Transcription failed';
      setComposerNotice({
        message: msg,
        showConfigure: msg.toLowerCase().includes('voice model'),
      });
    } finally {
      setIsTranscribing(false);
    }
  };

  const handleMicToggle = async () => {
    if (isTranscribing) return;

    if (isRecording) {
      setIsRecording(false);
      if (mediaRecorderRef.current && mediaRecorderRef.current.state !== 'inactive') {
        mediaRecorderRef.current.stop();
      } else {
        stopRecordingResources();
      }
      return;
    }

    if (!voiceConfigured) {
      setComposerNotice({
        message: 'Set a Voice (STT) model in Settings → Models to enable voice input.',
        showConfigure: true,
      });
      return;
    }

    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === 'undefined') {
      setComposerNotice({
        message: 'Audio recording is not supported in this browser.',
      });
      return;
    }

    setComposerNotice(null);
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      mediaStreamRef.current = stream;
      const chosenMime = pickSupportedAudioMimeType();
      const recorder = chosenMime
        ? new MediaRecorder(stream, { mimeType: chosenMime })
        : new MediaRecorder(stream);
      mediaRecorderRef.current = recorder;
      audioChunksRef.current = [];

      recorder.ondataavailable = (ev) => {
        if (ev.data.size > 0) {
          audioChunksRef.current.push(ev.data);
        }
      };

      recorder.onstop = () => {
        const finalMime = recorder.mimeType || chosenMime || 'audio/webm';
        const blob = new Blob(audioChunksRef.current, { type: finalMime });
        audioChunksRef.current = [];
        stopRecordingResources();
        if (blob.size > 0) {
          void transcribeBlob(blob, finalMime);
        }
      };

      recorder.start();
      setRecordSeconds(0);
      setIsRecording(true);
      timerRef.current = window.setInterval(() => {
        setRecordSeconds((s) => s + 1);
      }, 1000);
    } catch (err) {
      stopRecordingResources();
      setIsRecording(false);
      setComposerNotice({
        message:
          err instanceof Error
            ? `Microphone unavailable: ${err.message}`
            : 'Microphone permission denied.',
      });
    }
  };

  const handleImageFiles = async (files: FileList | File[]) => {
    setComposerNotice(null);
    const { parts, rejected } = await readImageFilesAsParts(files);
    if (parts.length > 0) {
      onAddImages(parts);
    }
    if (rejected > 0) {
      setComposerNotice({
        message: 'Only image files can be attached.',
      });
    }
  };

  const handlePaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const items = Array.from(e.clipboardData?.items ?? []);
    const imageFiles: File[] = [];
    for (const item of items) {
      if (item.kind === 'file' && item.type.startsWith('image/')) {
        const f = item.getAsFile();
        if (f) imageFiles.push(f);
      }
    }
    if (imageFiles.length > 0) {
      if (!e.clipboardData.getData('text/plain')) {
        e.preventDefault();
      }
      void handleImageFiles(imageFiles);
    }
  };

  const handleDragOver = (e: DragEvent<HTMLFormElement>) => {
    if (Array.from(e.dataTransfer.types).includes('Files')) {
      e.preventDefault();
      if (!isDragging) setIsDragging(true);
    }
  };

  const handleDragLeave = (e: DragEvent<HTMLFormElement>) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node)) {
      setIsDragging(false);
    }
  };

  const handleDrop = (e: DragEvent<HTMLFormElement>) => {
    e.preventDefault();
    setIsDragging(false);
    if (e.dataTransfer.files?.length) {
      void handleImageFiles(e.dataTransfer.files);
    }
  };

  const handleTogglePicker = () => {
    const next = !pickerOpen;
    setPickerOpen(next);
    if (next && availableModels.length === 0) {
      onFetchModels();
    }
  };

  const handleFormSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!canSubmit) return;
    onSubmit();
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (sendShortcut === 'cmd-enter') {
      if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        if (canSubmit) {
          formRef.current?.requestSubmit();
        }
      }
      return;
    }

    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      if (e.nativeEvent.isComposing || e.keyCode === 229) {
        return;
      }
      if (canSubmit) {
        formRef.current?.requestSubmit();
      }
    }
  };

  const modelChoices = Array.from(
    new Set([
      ...(config?.openai_model ? [config.openai_model] : []),
      ...(config?.fallback_models ?? []),
      ...availableModels,
    ]),
  );

  const shortcutLabel = sendShortcut === 'cmd-enter' ? '⌘↵' : 'Enter';

  return (
    <div className="px-4 pb-4 pt-2 shrink-0" style={{ backgroundColor: 'var(--bg-page)' }}>
      <form
        ref={formRef}
        onSubmit={handleFormSubmit}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
        className={`${CONVERSATION_WIDTH_CLASS[conversationWidth]} mx-auto rounded-2xl border p-3 transition-colors`}
        style={{
          backgroundColor: 'var(--bg-surface)',
          borderColor: isDragging ? 'var(--accent)' : 'var(--border-strong)',
        }}
      >
        <input
          ref={fileInputRef}
          id="chat-image-upload"
          type="file"
          accept="image/*"
          multiple
          className="visually-hidden"
          onChange={(e) => {
            if (e.target.files?.length) {
              void handleImageFiles(e.target.files);
            }
            e.target.value = '';
          }}
        />

        {attachedImages.length > 0 && (
          <div className="flex flex-wrap gap-2 pb-2.5">
            {attachedImages.map((img, idx) => (
              <div
                key={`${img.filename ?? 'img'}-${idx}`}
                className="relative group rounded-xl border overflow-hidden"
                style={{
                  backgroundColor: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                }}
              >
                <img
                  src={img.url}
                  alt={img.filename || 'Attached image'}
                  className="w-14 h-14 object-cover block"
                />
                <button
                  type="button"
                  onClick={() => onRemoveImage(idx)}
                  aria-label={`Remove ${img.filename || 'attached image'}`}
                  className="absolute top-0.5 right-0.5 w-5 h-5 rounded-full flex items-center justify-center cursor-pointer"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    color: 'var(--text-primary)',
                    border: '1px solid var(--border-strong)',
                  }}
                >
                  <X className="w-3 h-3" aria-hidden="true" />
                </button>
              </div>
            ))}
          </div>
        )}

        {imageBlocked && (
          <div
            role="alert"
            className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 mb-2.5 rounded-xl border text-xs"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--status-error)',
              color: 'var(--status-error)',
            }}
          >
            <span>
              Active model doesn&apos;t support images. Set a Vision model or enable vision for this model.
            </span>
            <button
              type="button"
              onClick={onOpenModelSettings}
              className="px-2.5 py-1 rounded-lg border font-medium cursor-pointer min-h-[28px]"
              style={{
                backgroundColor: 'var(--bg-surface)',
                borderColor: 'var(--border-strong)',
                color: 'var(--text-primary)',
              }}
            >
              Configure vision
            </button>
          </div>
        )}

        {composerNotice && (
          <div
            role="alert"
            className="flex flex-wrap items-center justify-between gap-2 px-3 py-2 mb-2.5 rounded-xl border text-xs"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-strong)',
              color: 'var(--text-primary)',
            }}
          >
            <span>{composerNotice.message}</span>
            <div className="flex items-center gap-1.5">
              {composerNotice.showConfigure && (
                <button
                  type="button"
                  onClick={() => {
                    setComposerNotice(null);
                    onOpenModelSettings();
                  }}
                  className="px-2.5 py-1 rounded-lg border font-medium cursor-pointer min-h-[28px]"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-strong)',
                    color: 'var(--text-primary)',
                  }}
                >
                  Open Models
                </button>
              )}
              <button
                type="button"
                onClick={() => setComposerNotice(null)}
                aria-label="Dismiss notice"
                className="p-1 rounded-lg cursor-pointer"
                style={{ color: 'var(--text-muted)' }}
              >
                <X className="w-3.5 h-3.5" aria-hidden="true" />
              </button>
            </div>
          </div>
        )}

        <label htmlFor="chat-input" className="visually-hidden">
          Message LightBot
        </label>
        <textarea
          ref={textareaRef}
          id="chat-input"
          rows={1}
          value={input}
          onChange={(e) => onChange(e.target.value)}
          onKeyDown={handleKeyDown}
          onPaste={handlePaste}
          placeholder={
            isRecording
              ? 'Recording voice… click stop when finished'
              : isTranscribing
                ? 'Transcribing speech…'
                : 'Ask anything, paste an image, or speak…'
          }
          className="w-full resize-none bg-transparent text-sm leading-relaxed border-0 p-0 focus:outline-none max-h-[180px]"
          style={{ color: 'var(--text-primary)' }}
        />

        <div className="flex items-center justify-between gap-2 pt-2.5 mt-1">
          <div className="flex items-center gap-1.5 min-w-0">
            <button
              type="button"
              onClick={() => fileInputRef.current?.click()}
              aria-label="Attach image"
              disabled={isBusy}
              className="inline-flex items-center justify-center w-8 h-8 rounded-lg border transition-colors cursor-pointer disabled:opacity-40"
              style={{
                backgroundColor: 'var(--bg-elevated)',
                borderColor: 'var(--border-subtle)',
                color: 'var(--text-muted)',
              }}
            >
              <ImagePlus className="w-4 h-4" aria-hidden="true" />
            </button>

            <button
              type="button"
              onClick={() => void handleMicToggle()}
              aria-label={
                isRecording
                  ? 'Stop voice recording'
                  : isTranscribing
                    ? 'Transcribing audio'
                    : 'Record voice input'
              }
              aria-pressed={isRecording}
              disabled={isBusy || isTranscribing}
              className="inline-flex items-center gap-1.5 px-2 h-8 rounded-lg border text-xs transition-colors cursor-pointer disabled:opacity-50"
              style={{
                backgroundColor: isRecording
                  ? 'var(--bg-surface)'
                  : 'var(--bg-elevated)',
                borderColor: isRecording
                  ? 'var(--status-error)'
                  : 'var(--border-subtle)',
                color: isRecording
                  ? 'var(--status-error)'
                  : voiceConfigured
                    ? 'var(--text-primary)'
                    : 'var(--text-muted)',
              }}
            >
              {isTranscribing ? (
                <>
                  <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                  <span className="hidden sm:inline">Transcribing</span>
                </>
              ) : isRecording ? (
                <>
                  <Square className="w-3 h-3 fill-current" aria-hidden="true" />
                  <span className="tabular-nums font-medium">
                    {formatDuration(recordSeconds)}
                  </span>
                </>
              ) : (
                <Mic className="w-4 h-4" aria-hidden="true" />
              )}
            </button>

            <div ref={pickerRef} className="relative min-w-0">
              <button
                type="button"
                onClick={handleTogglePicker}
                aria-expanded={pickerOpen}
                aria-haspopup="listbox"
                className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border transition-colors cursor-pointer min-h-[32px] max-w-[240px]"
                style={{
                  backgroundColor: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-muted)',
                }}
              >
                <ChevronUp
                  className={`w-3.5 h-3.5 shrink-0 transition-transform ${pickerOpen ? 'rotate-180' : ''}`}
                  aria-hidden="true"
                />
                <span className="truncate">
                  {attachedImages.length > 0 && dedicatedVisionModel
                    ? `Vision: ${dedicatedVisionModel}`
                    : config?.openai_model || 'Configure model'}
                </span>
              </button>

              {pickerOpen && (
                <div
                  role="listbox"
                  aria-label="Select model"
                  className="absolute left-0 bottom-full mb-2 w-72 rounded-xl border shadow-xl z-20 overflow-hidden"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-strong)',
                  }}
                >
                  <div
                    className="flex items-center justify-between px-3 py-2 border-b text-[11px] font-medium"
                    style={{
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-muted)',
                    }}
                  >
                    <span>Models</span>
                    <button
                      type="button"
                      onClick={onFetchModels}
                      disabled={fetchingModels}
                      aria-label="Refresh models"
                      className="inline-flex items-center gap-1 cursor-pointer min-h-[24px] px-1.5 rounded"
                      style={{ color: 'var(--text-primary)' }}
                    >
                      <RefreshCw
                        className={`w-3 h-3 ${fetchingModels ? 'animate-spin' : ''}`}
                        aria-hidden="true"
                      />
                      <span>Refresh</span>
                    </button>
                  </div>

                  <div className="max-h-52 overflow-y-auto p-1.5 space-y-0.5">
                    {modelChoices.map((m) => {
                      const selected = config?.openai_model === m;
                      const isVision = modelCapabilities[m]?.vision === true;
                      return (
                        <button
                          key={m}
                          type="button"
                          role="option"
                          aria-selected={selected}
                          onClick={() => {
                            setPickerOpen(false);
                            void onSelectModel(m);
                          }}
                          className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg text-xs text-left cursor-pointer min-h-[32px]"
                          style={{
                            backgroundColor: selected
                              ? 'var(--bg-hover)'
                              : 'transparent',
                            color: 'var(--text-primary)',
                          }}
                        >
                          <span className="truncate">{m}</span>
                          <span className="inline-flex items-center gap-1.5 shrink-0">
                            {isVision && (
                              <span
                                className="px-1.5 py-0.5 rounded text-[10px] border"
                                style={{
                                  borderColor: 'var(--border-subtle)',
                                  color: 'var(--text-muted)',
                                }}
                              >
                                Vision
                              </span>
                            )}
                            {selected && (
                              <Check className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                            )}
                          </span>
                        </button>
                      );
                    })}
                  </div>

                  <div
                    className="border-t p-1.5"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <button
                      type="button"
                      onClick={() => {
                        setPickerOpen(false);
                        onOpenModelSettings();
                      }}
                      className="w-full flex items-center gap-2 px-2.5 py-1.5 rounded-lg text-xs cursor-pointer min-h-[32px]"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      <Settings2 className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                      <span>All model settings…</span>
                    </button>
                  </div>
                </div>
              )}
            </div>
          </div>

          <div className="flex items-center gap-2 shrink-0">
            <div ref={permRef} className="relative">
              {(() => {
                const activeMeta =
                  PERMISSION_PRESETS.find((p) => p.value === permissionPreset) ??
                  PERMISSION_PRESETS[1];
                const ActiveIcon = PERMISSION_ICONS[activeMeta.value];
                return (
                  <button
                    type="button"
                    onClick={() => {
                      setPickerOpen(false);
                      setPermOpen((v) => !v);
                    }}
                    aria-expanded={permOpen}
                    aria-haspopup="listbox"
                    aria-label={`Local permissions: ${activeMeta.label}`}
                    className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border transition-colors cursor-pointer min-h-[32px]"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: permOpen ? 'var(--border-strong)' : 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  >
                    <ActiveIcon className="w-3.5 h-3.5 shrink-0 opacity-80" aria-hidden="true" />
                    <span className="font-medium">{activeMeta.label}</span>
                    <ChevronUp
                      className={`w-3 h-3 shrink-0 opacity-75 transition-transform ${permOpen ? 'rotate-180' : ''}`}
                      aria-hidden="true"
                    />
                  </button>
                );
              })()}

              {permOpen && (
                <div
                  role="listbox"
                  aria-label="Local Permissions"
                  className="absolute right-0 bottom-full mb-2 w-72 rounded-xl border shadow-xl z-20 overflow-hidden"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-strong)',
                  }}
                >
                  <div
                    className="flex items-center justify-between px-3 py-2 border-b text-[11px] font-medium"
                    style={{
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-muted)',
                    }}
                  >
                    <span>Local Permissions</span>
                    <button
                      type="button"
                      onClick={() => {
                        setPermOpen(false);
                        onOpenPermissionsSettings();
                      }}
                      title="Open Global Permissions in Settings"
                      aria-label="Open Global Permissions in Settings"
                      className="inline-flex items-center gap-1 cursor-pointer hover:opacity-80"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      <Settings2 className="w-3 h-3" aria-hidden="true" />
                      <span>Global</span>
                    </button>
                  </div>

                  <div className="p-1.5 space-y-0.5">
                    {PERMISSION_PRESETS.map((item) => {
                      const selected = permissionPreset === item.value;
                      const isGlobal = globalPermissionPreset === item.value;
                      const Icon = PERMISSION_ICONS[item.value];
                      return (
                        <button
                          key={item.value}
                          type="button"
                          role="option"
                          aria-selected={selected}
                          onClick={() => {
                            onSelectPermissionPreset(item.value);
                            setPermOpen(false);
                          }}
                          className="w-full flex items-start justify-between gap-2 px-2.5 py-2 rounded-lg text-left cursor-pointer"
                          style={{
                            backgroundColor: selected ? 'var(--bg-hover)' : 'transparent',
                            color: 'var(--text-primary)',
                          }}
                        >
                          <div className="flex items-start gap-2 min-w-0">
                            <Icon
                              className="w-3.5 h-3.5 shrink-0 mt-0.5 opacity-80"
                              aria-hidden="true"
                            />
                            <div className="min-w-0">
                              <div className="flex items-center gap-1.5 flex-wrap text-xs font-medium">
                                <span>{item.label}</span>
                                {isGlobal && (
                                  <span
                                    className="text-[10px] font-normal px-1.5 py-0.5 rounded border"
                                    style={{
                                      borderColor: 'var(--border-subtle)',
                                      color: 'var(--text-muted)',
                                    }}
                                  >
                                    From settings
                                  </span>
                                )}
                              </div>
                              <div
                                className="text-[11px] mt-0.5 leading-snug"
                                style={{ color: 'var(--text-muted)' }}
                              >
                                {item.description}
                              </div>
                            </div>
                          </div>
                          {selected && (
                            <Check className="w-3.5 h-3.5 shrink-0 mt-0.5" aria-hidden="true" />
                          )}
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>

            <span
              className="hidden sm:inline text-[11px]"
              style={{ color: 'var(--text-muted)' }}
            >
              {shortcutLabel}
            </span>

            {isBusy ? (
              <button
                type="button"
                onClick={onStop}
                aria-label="Stop response"
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-semibold cursor-pointer min-h-[34px]"
                style={{
                  backgroundColor: 'var(--bg-elevated)',
                  color: 'var(--text-primary)',
                  border: '1px solid var(--border-strong)',
                }}
              >
                <Square className="w-3.5 h-3.5 fill-current" aria-hidden="true" />
                <span>Stop</span>
              </button>
            ) : (
              <button
                type="submit"
                disabled={!canSubmit}
                aria-label="Send message"
                className="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-xl text-xs font-semibold transition-opacity disabled:opacity-35 cursor-pointer disabled:cursor-not-allowed min-h-[34px]"
                style={{
                  backgroundColor: 'var(--accent)',
                  color: 'var(--accent-contrast)',
                }}
              >
                <ArrowUp className="w-4 h-4" aria-hidden="true" />
                <span>Send</span>
              </button>
            )}
          </div>
        </div>
      </form>
    </div>
  );
}
