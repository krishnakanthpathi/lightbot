import { ArrowUp, Check, ChevronUp, RefreshCw, Settings2, Square } from 'lucide-react';
import {
  type FormEvent,
  type KeyboardEvent,
  useEffect,
  useRef,
  useState,
} from 'react';
import { CONVERSATION_WIDTH_CLASS } from '../hooks/usePreferences';
import type {
  BotConfig,
  ConversationWidthPreference,
  SendShortcut,
} from '../types/config';

interface ChatComposerProps {
  input: string;
  onChange: (value: string) => void;
  onSubmit: () => void;
  onStop: () => void;
  status: 'submitted' | 'streaming' | 'ready' | 'error';
  config: BotConfig | null;
  availableModels: string[];
  fetchingModels: boolean;
  conversationWidth: ConversationWidthPreference;
  sendShortcut: SendShortcut;
  onFetchModels: () => void;
  onSelectModel: (model: string) => Promise<void>;
  onOpenModelSettings: () => void;
}

export function ChatComposer({
  input,
  onChange,
  onSubmit,
  onStop,
  status,
  config,
  availableModels,
  fetchingModels,
  conversationWidth,
  sendShortcut,
  onFetchModels,
  onSelectModel,
  onOpenModelSettings,
}: ChatComposerProps) {
  const formRef = useRef<HTMLFormElement>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const pickerRef = useRef<HTMLDivElement>(null);
  const [pickerOpen, setPickerOpen] = useState(false);

  const isBusy = status === 'submitted' || status === 'streaming';

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 180)}px`;
  }, [input]);

  useEffect(() => {
    if (!pickerOpen) return;
    const onDocClick = (e: MouseEvent) => {
      if (pickerRef.current && !pickerRef.current.contains(e.target as Node)) {
        setPickerOpen(false);
      }
    };
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape') {
        setPickerOpen(false);
      }
    };
    document.addEventListener('mousedown', onDocClick);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('mousedown', onDocClick);
      document.removeEventListener('keydown', onKey);
    };
  }, [pickerOpen]);

  const handleTogglePicker = () => {
    const next = !pickerOpen;
    setPickerOpen(next);
    if (next && availableModels.length === 0) {
      onFetchModels();
    }
  };

  const handleFormSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (isBusy || !input.trim()) return;
    onSubmit();
  };

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (sendShortcut === 'cmd-enter') {
      if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) {
        e.preventDefault();
        if (!isBusy && input.trim()) {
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
      if (!isBusy && input.trim()) {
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
        className={`${CONVERSATION_WIDTH_CLASS[conversationWidth]} mx-auto rounded-2xl border p-3`}
        style={{
          backgroundColor: 'var(--bg-surface)',
          borderColor: 'var(--border-strong)',
        }}
      >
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
          placeholder="Ask anything…"
          className="w-full resize-none bg-transparent text-sm leading-relaxed border-0 p-0 focus:outline-none max-h-[180px]"
          style={{ color: 'var(--text-primary)' }}
        />

        <div className="flex items-center justify-between gap-2 pt-2.5 mt-1">
          <div ref={pickerRef} className="relative min-w-0">
            <button
              type="button"
              onClick={handleTogglePicker}
              aria-expanded={pickerOpen}
              aria-haspopup="listbox"
              className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs border transition-colors cursor-pointer min-h-[30px] max-w-[260px]"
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
                {config?.openai_model || 'Configure model'}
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
                        {selected && (
                          <Check className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                        )}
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

          <div className="flex items-center gap-2 shrink-0">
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
                disabled={!input.trim()}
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
