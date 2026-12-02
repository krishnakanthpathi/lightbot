import {
  Cpu,
  Database,
  Eye,
  EyeOff,
  Keyboard,
  MessageSquareText,
  Palette,
  Plug,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Sparkles,
  Wrench,
  X,
} from 'lucide-react';
import { type FormEvent, useEffect, useMemo, useRef, useState } from 'react';
import type { ModelsLookupOptions } from '../hooks/useConfig';
import type {
  BotConfig,
  ConfigPatch,
  MessageDensity,
  PresetName,
  SendShortcut,
  ThemePreference,
  UiPreferences,
} from '../types/config';

type SettingsTab =
  | 'general'
  | 'appearance'
  | 'models'
  | 'chat'
  | 'shortcuts'
  | 'tools'
  | 'skills'
  | 'memory'
  | 'gateways';

interface SettingsModalProps {
  open: boolean;
  initialTab?: SettingsTab;
  config: BotConfig | null;
  availableModels: string[];
  modelsError: string | null;
  fetchingModels: boolean;
  prefs: UiPreferences;
  onUpdatePref: <K extends keyof UiPreferences>(
    key: K,
    value: UiPreferences[K],
  ) => void;
  onClearAllChats: () => void;
  onFetchModels: (opts?: ModelsLookupOptions) => void;
  onClearModels: () => void;
  onSaveConfig: (patch: ConfigPatch) => Promise<BotConfig>;
  onClose: () => void;
}

const PRESET_CARDS: Array<{
  id: PresetName;
  name: string;
  desc: string;
  url: string;
  model: string;
  fallbacks: string;
}> = [
  {
    id: 'ollama',
    name: 'Ollama',
    desc: 'Local OpenAI-compatible runtime on port 11434.',
    url: 'http://127.0.0.1:11434/v1',
    model: 'llama3.2',
    fallbacks: '',
  },
  {
    id: 'groq',
    name: 'Groq',
    desc: 'Fast cloud inference for Llama, GPT-OSS, and Qwen.',
    url: 'https://api.groq.com/openai/v1',
    model: 'openai/gpt-oss-120b',
    fallbacks: 'qwen/qwen3-32b',
  },
  {
    id: 'openrouter',
    name: 'OpenRouter',
    desc: 'Unified gateway for multiple frontier and open models.',
    url: 'https://openrouter.ai/api/v1',
    model: 'openrouter/free',
    fallbacks: '',
  },
  {
    id: 'openai',
    name: 'OpenAI',
    desc: 'Standard OpenAI API endpoint.',
    url: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    fallbacks: '',
  },
];

const ACTIVE_NAV: Array<{
  id: SettingsTab;
  label: string;
  subtitle: string;
  icon: typeof SlidersHorizontal;
}> = [
  {
    id: 'general',
    label: 'General',
    subtitle: 'Configure chat input behavior, thoughts, and local history.',
    icon: SlidersHorizontal,
  },
  {
    id: 'appearance',
    label: 'Appearance',
    subtitle: 'Customize black & white monochrome theme and message density.',
    icon: Palette,
  },
  {
    id: 'models',
    label: 'Models',
    subtitle: 'Configure provider endpoint, active model, API key, and sampling.',
    icon: Cpu,
  },
  {
    id: 'chat',
    label: 'Chat & Prompt',
    subtitle: 'Configure context window turns and assistant system instructions.',
    icon: MessageSquareText,
  },
  {
    id: 'shortcuts',
    label: 'Shortcuts',
    subtitle: 'Keyboard shortcuts available across the workspace.',
    icon: Keyboard,
  },
];

const UPCOMING_NAV: Array<{
  id: SettingsTab;
  label: string;
  step: string;
  icon: typeof Wrench;
}> = [
  { id: 'tools', label: 'Tools', step: 'Next step', icon: Wrench },
  { id: 'skills', label: 'Skills', step: 'Next step', icon: Sparkles },
  { id: 'memory', label: 'Memory', step: 'Next step', icon: Database },
  { id: 'gateways', label: 'Gateways', step: 'Next step', icon: Plug },
];

const SEARCH_INDEX: Array<{
  tab: SettingsTab;
  tabLabel: string;
  title: string;
  description: string;
}> = [
  {
    tab: 'general',
    tabLabel: 'General',
    title: 'Send message',
    description: 'Choose Enter or Cmd+Enter in the chat composer',
  },
  {
    tab: 'general',
    tabLabel: 'General',
    title: 'Thought blocks',
    description: 'Default expanded or collapsed state for thinking process',
  },
  {
    tab: 'general',
    tabLabel: 'General',
    title: 'Auto-scroll while streaming',
    description: 'Follow new tokens automatically as they stream',
  },
  {
    tab: 'general',
    tabLabel: 'General',
    title: 'Clear conversations',
    description: 'Remove local browser chat history',
  },
  {
    tab: 'appearance',
    tabLabel: 'Appearance',
    title: 'Theme',
    description: 'Monochrome Dark, Monochrome Light, or System preference',
  },
  {
    tab: 'appearance',
    tabLabel: 'Appearance',
    title: 'Message density',
    description: 'Comfortable or compact spacing in the thread',
  },
  {
    tab: 'models',
    tabLabel: 'Models',
    title: 'Provider preset',
    description: 'Ollama, Groq, OpenRouter, or OpenAI endpoint presets',
  },
  {
    tab: 'models',
    tabLabel: 'Models',
    title: 'OpenAI-compatible Base URL',
    description: 'Target API endpoint URL',
  },
  {
    tab: 'models',
    tabLabel: 'Models',
    title: 'Primary model & Load models',
    description: 'Select active chat model and query provider models',
  },
  {
    tab: 'models',
    tabLabel: 'Models',
    title: 'API key & Fallback models',
    description: 'Authentication key and fallback model chain',
  },
  {
    tab: 'models',
    tabLabel: 'Models',
    title: 'Temperature',
    description: 'Sampling randomness between 0.0 and 2.0',
  },
  {
    tab: 'chat',
    tabLabel: 'Chat & Prompt',
    title: 'History turns',
    description: 'Maximum conversation turns sent to the model',
  },
  {
    tab: 'chat',
    tabLabel: 'Chat & Prompt',
    title: 'System prompt',
    description: 'Base instruction sent before conversation messages',
  },
  {
    tab: 'shortcuts',
    tabLabel: 'Shortcuts',
    title: 'Keyboard shortcuts',
    description: 'Toggle sidebar, open settings, send message, close modal',
  },
];

export function SettingsModal({
  open,
  initialTab = 'general',
  config,
  availableModels,
  modelsError,
  fetchingModels,
  prefs,
  onUpdatePref,
  onClearAllChats,
  onFetchModels,
  onClearModels,
  onSaveConfig,
  onClose,
}: SettingsModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const pointerDownOutsideRef = useRef(false);

  const [activeTab, setActiveTab] = useState<SettingsTab>(initialTab);
  const [searchQuery, setSearchQuery] = useState('');
  const [confirmClearChats, setConfirmClearChats] = useState(false);

  const [baseUrl, setBaseUrl] = useState('');
  const [model, setModel] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [showKey, setShowKey] = useState(false);
  const [fallbacks, setFallbacks] = useState('');
  const [temperature, setTemperature] = useState('0.2');
  const [historyTurns, setHistoryTurns] = useState('12');
  const [systemPrompt, setSystemPrompt] = useState('');
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState<string | null>(null);
  const [savedNotice, setSavedNotice] = useState(false);

  useEffect(() => {
    const dialog = dialogRef.current;
    if (!dialog) return;
    if (open && !dialog.open) {
      setActiveTab(initialTab);
      setSearchQuery('');
      setConfirmClearChats(false);
      setSavedNotice(false);
      setSaveError(null);
      if (config) {
        setBaseUrl(config.openai_base_url);
        setModel(config.openai_model);
        setApiKey('');
        setFallbacks(config.fallback_models.join(', '));
        setTemperature(String(Number(config.temperature.toFixed(2))));
        setHistoryTurns(String(config.history_turns));
        setSystemPrompt(config.system_prompt);
      }
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  }, [open, initialTab, config]);

  const handleNativeClose = () => {
    if (dialogRef.current) {
      dialogRef.current.returnValue = '';
    }
    onClose();
  };

  const isOutsideDialog = (
    clientX: number,
    clientY: number,
    el: HTMLDialogElement,
  ) => {
    const rect = el.getBoundingClientRect();
    return (
      clientX < rect.left ||
      clientX > rect.right ||
      clientY < rect.top ||
      clientY > rect.bottom
    );
  };

  const applyPresetLocally = async (presetId: PresetName) => {
    const preset = PRESET_CARDS.find((p) => p.id === presetId);
    if (!preset) return;
    setBaseUrl(preset.url);
    setModel(preset.model);
    setFallbacks(preset.fallbacks);
    setSavedNotice(false);
    setSaveError(null);
    onClearModels();

    const nextKey =
      apiKey.trim() ||
      (preset.id === 'ollama' && !config?.has_api_key ? 'ollama' : undefined);
    if (preset.id === 'ollama' && !config?.has_api_key) {
      setApiKey('ollama');
    }

    setSaving(true);
    try {
      await onSaveConfig({
        openai_base_url: preset.url,
        openai_model: preset.model,
        ...(nextKey ? { openai_api_key: nextKey } : {}),
        fallback_models: preset.fallbacks
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
      });
      if (preset.id === 'ollama' && !config?.has_api_key) {
        setApiKey('');
      }
      setSavedNotice(true);
      window.setTimeout(() => setSavedNotice(false), 2200);
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : 'Failed switching provider');
    } finally {
      setSaving(false);
    }

    onFetchModels({
      baseUrl: preset.url,
      apiKey: nextKey,
    });
  };

  const handleSelectModelChip = async (selectedModel: string) => {
    setModel(selectedModel);
    setSavedNotice(false);
    setSaveError(null);
    setSaving(true);
    try {
      await onSaveConfig({
        openai_base_url: baseUrl.trim(),
        openai_model: selectedModel,
        ...(apiKey.trim() ? { openai_api_key: apiKey.trim() } : {}),
      });
      setSavedNotice(true);
      window.setTimeout(() => setSavedNotice(false), 2200);
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : 'Failed selecting model');
    } finally {
      setSaving(false);
    }
  };

  const handleSaveBackend = async (e?: FormEvent) => {
    e?.preventDefault();
    setSaving(true);
    setSaveError(null);
    setSavedNotice(false);
    try {
      const parsedTemp = Number.parseFloat(temperature);
      const parsedTurns = Number.parseInt(historyTurns, 10);
      await onSaveConfig({
        openai_base_url: baseUrl.trim(),
        openai_model: model.trim(),
        ...(apiKey.trim() ? { openai_api_key: apiKey.trim() } : {}),
        fallback_models: fallbacks
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        temperature: Number.isFinite(parsedTemp) ? parsedTemp : 0.2,
        history_turns: Number.isFinite(parsedTurns) ? parsedTurns : 12,
        system_prompt: systemPrompt,
      });
      setApiKey('');
      setSavedNotice(true);
      window.setTimeout(() => setSavedNotice(false), 2200);
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : 'Failed saving settings');
    } finally {
      setSaving(false);
    }
  };

  const hasBackendEdits = useMemo(() => {
    if (!config) return false;
    const savedTemp = String(Number(config.temperature.toFixed(2)));
    return (
      baseUrl.trim() !== config.openai_base_url ||
      model.trim() !== config.openai_model ||
      apiKey.trim().length > 0 ||
      fallbacks !== config.fallback_models.join(', ') ||
      temperature !== savedTemp ||
      historyTurns !== String(config.history_turns) ||
      systemPrompt !== config.system_prompt
    );
  }, [
    config,
    baseUrl,
    model,
    apiKey,
    fallbacks,
    temperature,
    historyTurns,
    systemPrompt,
  ]);

  const searchResults = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return [];
    return SEARCH_INDEX.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.description.toLowerCase().includes(q) ||
        item.tabLabel.toLowerCase().includes(q),
    );
  }, [searchQuery]);

  const activeMeta = ACTIVE_NAV.find((t) => t.id === activeTab);
  const upcomingMeta = UPCOMING_NAV.find((t) => t.id === activeTab);

  const renderSegmented = <T extends string>(
    options: Array<{ value: T; label: string }>,
    current: T,
    onSelect: (val: T) => void,
  ) => (
    <div
      className="inline-flex rounded-lg p-0.5 border shrink-0"
      style={{
        backgroundColor: 'var(--bg-elevated)',
        borderColor: 'var(--border-subtle)',
      }}
    >
      {options.map((opt) => {
        const selected = current === opt.value;
        return (
          <button
            key={opt.value}
            type="button"
            aria-pressed={selected}
            onClick={() => onSelect(opt.value)}
            className="px-3 py-1 rounded-md text-xs font-medium transition-colors cursor-pointer min-h-[28px]"
            style={{
              backgroundColor: selected ? 'var(--bg-surface)' : 'transparent',
              color: selected ? 'var(--text-primary)' : 'var(--text-muted)',
              border: selected
                ? '1px solid var(--border-strong)'
                : '1px solid transparent',
            }}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );

  return (
    <dialog
      ref={dialogRef}
      className="settings-dashboard"
      {...({ closedby: 'any' } as Record<string, string>)}
      aria-labelledby="settings-dashboard-title"
      onClose={handleNativeClose}
      onPointerDown={(e) => {
        if ('closedBy' in HTMLDialogElement.prototype || !dialogRef.current) {
          return;
        }
        pointerDownOutsideRef.current = isOutsideDialog(
          e.clientX,
          e.clientY,
          dialogRef.current,
        );
      }}
      onPointerUp={(e) => {
        if ('closedBy' in HTMLDialogElement.prototype || !dialogRef.current) {
          return;
        }
        if (
          pointerDownOutsideRef.current &&
          isOutsideDialog(e.clientX, e.clientY, dialogRef.current)
        ) {
          dialogRef.current.close();
        }
        pointerDownOutsideRef.current = false;
      }}
    >
      {/* Left Navigation Rail */}
      <aside
        aria-label="Settings sections"
        className="w-full md:w-[230px] shrink-0 flex flex-col border-b md:border-b-0 md:border-r"
        style={{
          backgroundColor: 'var(--bg-sidebar)',
          borderColor: 'var(--border-subtle)',
        }}
      >
        <div className="p-3 shrink-0">
          <label htmlFor="settings-search" className="visually-hidden">
            Search settings
          </label>
          <div
            className="flex items-center gap-2 px-2.5 py-1.5 rounded-lg border"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
            }}
          >
            <Search
              className="w-3.5 h-3.5 shrink-0"
              style={{ color: 'var(--text-muted)' }}
              aria-hidden="true"
            />
            <input
              id="settings-search"
              type="search"
              autoFocus
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search settings"
              className="w-full bg-transparent border-0 text-xs focus:outline-none p-0"
              style={{ color: 'var(--text-primary)' }}
            />
          </div>
        </div>

        <nav className="flex-1 min-h-0 overflow-y-auto px-2 pb-3 space-y-4">
          <div>
            <p
              className="px-2.5 mb-1 text-[11px] font-medium"
              style={{ color: 'var(--text-muted)' }}
            >
              Settings
            </p>
            <ul className="space-y-0.5 m-0 p-0 list-none">
              {ACTIVE_NAV.map((item) => {
                const Icon = item.icon;
                const selected = !searchQuery.trim() && activeTab === item.id;
                return (
                  <li key={item.id}>
                    <button
                      type="button"
                      onClick={() => {
                        setSearchQuery('');
                        setActiveTab(item.id);
                      }}
                      className="w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-lg text-[13px] cursor-pointer min-h-[34px] text-left"
                      style={{
                        backgroundColor: selected
                          ? 'var(--bg-hover)'
                          : 'transparent',
                        color: selected
                          ? 'var(--text-primary)'
                          : 'var(--text-muted)',
                        fontWeight: selected ? 500 : 400,
                      }}
                    >
                      <Icon className="w-4 h-4 shrink-0" aria-hidden="true" />
                      <span>{item.label}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>

          <div>
            <p
              className="px-2.5 mb-1 text-[11px] font-medium"
              style={{ color: 'var(--text-muted)' }}
            >
              Upcoming
            </p>
            <ul className="space-y-0.5 m-0 p-0 list-none">
              {UPCOMING_NAV.map((item) => {
                const Icon = item.icon;
                const selected = !searchQuery.trim() && activeTab === item.id;
                return (
                  <li key={item.id}>
                    <button
                      type="button"
                      onClick={() => {
                        setSearchQuery('');
                        setActiveTab(item.id);
                      }}
                      className="w-full flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-lg text-[13px] cursor-pointer min-h-[34px] text-left opacity-70 hover:opacity-100"
                      style={{
                        backgroundColor: selected
                          ? 'var(--bg-hover)'
                          : 'transparent',
                        color: 'var(--text-muted)',
                      }}
                    >
                      <span className="flex items-center gap-2.5">
                        <Icon className="w-4 h-4 shrink-0" aria-hidden="true" />
                        <span>{item.label}</span>
                      </span>
                      <span className="text-[10px] opacity-75">Soon</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </div>
        </nav>

        <div
          className="px-3.5 py-3 border-t text-xs hidden md:block shrink-0"
          style={{ borderColor: 'var(--border-subtle)' }}
        >
          <div className="font-medium truncate">LightBot Local</div>
          <div
            className="text-[11px] truncate"
            style={{ color: 'var(--text-muted)' }}
          >
            {config?.bind_addr ?? '127.0.0.1:4849'}
          </div>
        </div>
      </aside>

      {/* Right Content Pane */}
      <div className="flex-1 min-w-0 min-h-0 flex flex-col">
        <div
          className="flex items-start justify-between gap-4 px-7 pt-6 pb-4 border-b shrink-0"
          style={{ borderColor: 'var(--border-subtle)' }}
        >
          <div>
            <h1
              id="settings-dashboard-title"
              className="text-lg font-semibold m-0"
            >
              {searchQuery.trim()
                ? 'Search Results'
                : activeMeta?.label ?? upcomingMeta?.label ?? 'Settings'}
            </h1>
            <p
              className="text-xs mt-1 mb-0"
              style={{ color: 'var(--text-muted)' }}
            >
              {searchQuery.trim()
                ? `Showing matches for "${searchQuery.trim()}"`
                : activeMeta?.subtitle ??
                  'Planned for the next step after chat and settings.'}
            </p>
          </div>

          <button
            type="button"
            onClick={() => dialogRef.current?.close()}
            aria-label="Close settings"
            className="inline-flex items-center justify-center rounded-lg min-w-[34px] min-h-[34px] cursor-pointer"
            style={{ color: 'var(--text-muted)' }}
          >
            <X className="w-4 h-4" aria-hidden="true" />
          </button>
        </div>

        <form
          onSubmit={handleSaveBackend}
          className="flex-1 min-h-0 flex flex-col"
        >
          <div className="flex-1 min-h-0 overflow-y-auto px-7 py-5 space-y-6">
            {saveError && (
              <div
                role="alert"
                className="px-3.5 py-2.5 rounded-lg border text-xs"
                style={{
                  borderColor: 'var(--status-error)',
                  color: 'var(--status-error)',
                }}
              >
                {saveError}
              </div>
            )}

            {searchQuery.trim() ? (
              searchResults.length === 0 ? (
                <p className="text-sm" style={{ color: 'var(--text-muted)' }}>
                  No settings match &ldquo;{searchQuery.trim()}&rdquo;.
                </p>
              ) : (
                <ul className="space-y-2 m-0 p-0 list-none">
                  {searchResults.map((res) => (
                    <li key={`${res.tab}-${res.title}`}>
                      <button
                        type="button"
                        onClick={() => {
                          setActiveTab(res.tab);
                          setSearchQuery('');
                        }}
                        className="w-full flex items-center justify-between gap-4 px-4 py-3 rounded-xl border text-left cursor-pointer"
                        style={{
                          backgroundColor: 'var(--bg-elevated)',
                          borderColor: 'var(--border-subtle)',
                        }}
                      >
                        <div>
                          <div className="text-sm font-medium">{res.title}</div>
                          <div
                            className="text-xs mt-0.5"
                            style={{ color: 'var(--text-muted)' }}
                          >
                            {res.description}
                          </div>
                        </div>
                        <span
                          className="text-[11px] px-2 py-0.5 rounded border shrink-0"
                          style={{
                            borderColor: 'var(--border-strong)',
                            color: 'var(--text-muted)',
                          }}
                        >
                          {res.tabLabel}
                        </span>
                      </button>
                    </li>
                  ))}
                </ul>
              )
            ) : activeTab === 'general' ? (
              <div className="space-y-6">
                <section className="space-y-4">
                  <h2 className="text-xs font-semibold uppercase tracking-wider m-0" style={{ color: 'var(--text-muted)' }}>
                    Input Box
                  </h2>

                  <div className="flex items-center justify-between gap-4 py-2 border-b" style={{ borderColor: 'var(--border-subtle)' }}>
                    <div>
                      <div className="text-sm font-medium">Send message</div>
                      <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Choose which key sends a message in the chat composer.
                      </p>
                    </div>
                    {renderSegmented<SendShortcut>(
                      [
                        { value: 'enter', label: 'Enter' },
                        { value: 'cmd-enter', label: 'Cmd+Enter' },
                      ],
                      prefs.sendShortcut,
                      (val) => onUpdatePref('sendShortcut', val),
                    )}
                  </div>
                </section>

                <section className="space-y-4">
                  <h2 className="text-xs font-semibold uppercase tracking-wider m-0" style={{ color: 'var(--text-muted)' }}>
                    Streaming &amp; Reasoning
                  </h2>

                  <div className="flex items-center justify-between gap-4 py-2 border-b" style={{ borderColor: 'var(--border-subtle)' }}>
                    <div>
                      <div className="text-sm font-medium">Thought blocks</div>
                      <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Show thinking steps expanded or collapsed by default.
                      </p>
                    </div>
                    {renderSegmented<'expanded' | 'collapsed'>(
                      [
                        { value: 'expanded', label: 'Expanded' },
                        { value: 'collapsed', label: 'Collapsed' },
                      ],
                      prefs.defaultThoughtsOpen ? 'expanded' : 'collapsed',
                      (val) =>
                        onUpdatePref('defaultThoughtsOpen', val === 'expanded'),
                    )}
                  </div>

                  <div className="flex items-center justify-between gap-4 py-2 border-b" style={{ borderColor: 'var(--border-subtle)' }}>
                    <div>
                      <div className="text-sm font-medium">Auto-scroll</div>
                      <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Follow new streaming tokens automatically when near the bottom.
                      </p>
                    </div>
                    {renderSegmented<'on' | 'off'>(
                      [
                        { value: 'on', label: 'On' },
                        { value: 'off', label: 'Off' },
                      ],
                      prefs.autoScroll ? 'on' : 'off',
                      (val) => onUpdatePref('autoScroll', val === 'on'),
                    )}
                  </div>
                </section>

                <section className="space-y-3">
                  <h2 className="text-xs font-semibold uppercase tracking-wider m-0" style={{ color: 'var(--text-muted)' }}>
                    Local Conversations
                  </h2>
                  <div className="flex items-center justify-between gap-4 py-2">
                    <div>
                      <div className="text-sm font-medium">Clear chat history</div>
                      <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Delete all conversations saved in this browser.
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => {
                        if (!confirmClearChats) {
                          setConfirmClearChats(true);
                          return;
                        }
                        onClearAllChats();
                        setConfirmClearChats(false);
                      }}
                      className="px-3 py-1.5 rounded-lg text-xs font-medium border cursor-pointer min-h-[34px] shrink-0"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: confirmClearChats
                          ? 'var(--status-error)'
                          : 'var(--border-strong)',
                        color: confirmClearChats
                          ? 'var(--status-error)'
                          : 'var(--text-primary)',
                      }}
                    >
                      {confirmClearChats ? 'Confirm clear all' : 'Clear all'}
                    </button>
                  </div>
                </section>
              </div>
            ) : activeTab === 'appearance' ? (
              <div className="space-y-6">
                <section className="space-y-3">
                  <h2 className="text-xs font-semibold uppercase tracking-wider m-0" style={{ color: 'var(--text-muted)' }}>
                    Monochrome Theme
                  </h2>
                  <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
                    {(
                      [
                        {
                          id: 'dark',
                          title: 'Dark',
                          desc: 'High-contrast black & charcoal surface.',
                        },
                        {
                          id: 'light',
                          title: 'Light',
                          desc: 'Clean white & light gray monochrome.',
                        },
                        {
                          id: 'system',
                          title: 'System',
                          desc: 'Follow your macOS / browser theme.',
                        },
                      ] as Array<{ id: ThemePreference; title: string; desc: string }>
                    ).map((opt) => {
                      const selected = prefs.theme === opt.id;
                      return (
                        <button
                          key={opt.id}
                          type="button"
                          aria-pressed={selected}
                          onClick={() => onUpdatePref('theme', opt.id)}
                          className="p-3.5 rounded-xl border text-left cursor-pointer transition-colors"
                          style={{
                            backgroundColor: selected
                              ? 'var(--bg-elevated)'
                              : 'transparent',
                            borderColor: selected
                              ? 'var(--accent)'
                              : 'var(--border-subtle)',
                          }}
                        >
                          <div className="text-sm font-medium">{opt.title}</div>
                          <div
                            className="text-xs mt-1"
                            style={{ color: 'var(--text-muted)' }}
                          >
                            {opt.desc}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </section>

                <div className="flex items-center justify-between gap-4 py-2 border-y" style={{ borderColor: 'var(--border-subtle)' }}>
                  <div>
                    <div className="text-sm font-medium">Message density</div>
                    <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                      Spacing between user and assistant turns.
                    </p>
                  </div>
                  {renderSegmented<MessageDensity>(
                    [
                      { value: 'comfortable', label: 'Comfortable' },
                      { value: 'compact', label: 'Compact' },
                    ],
                    prefs.density,
                    (val) => onUpdatePref('density', val),
                  )}
                </div>

                <section className="space-y-2">
                  <div className="text-sm font-medium">Status color rules</div>
                  <p className="text-xs m-0" style={{ color: 'var(--text-muted)' }}>
                    The interface stays black &amp; white; colors are reserved strictly for live states:
                  </p>
                  <div className="flex flex-wrap gap-2 pt-1">
                    <span
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs border"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      <span
                        className="w-2 h-2 rounded-full"
                        style={{ backgroundColor: 'var(--status-calling)' }}
                        aria-hidden="true"
                      />
                      Calling / Running
                    </span>
                    <span
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs border"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      <span
                        className="w-2 h-2 rounded-full"
                        style={{ backgroundColor: 'var(--status-error)' }}
                        aria-hidden="true"
                      />
                      Failed
                    </span>
                    <span
                      className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-xs border"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      <span
                        className="w-2 h-2 rounded-full"
                        style={{ backgroundColor: 'var(--status-success)' }}
                        aria-hidden="true"
                      />
                      Success
                    </span>
                  </div>
                </section>
              </div>
            ) : activeTab === 'models' ? (
              <div className="space-y-5">
                <section className="space-y-2.5">
                  <div className="text-xs font-semibold uppercase tracking-wider" style={{ color: 'var(--text-muted)' }}>
                    Provider Presets
                  </div>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                    {PRESET_CARDS.map((p) => {
                      const active = baseUrl.trim().replace(/\/+$/, '') === p.url;
                      return (
                        <button
                          key={p.id}
                          type="button"
                          onClick={() => void applyPresetLocally(p.id)}
                          className="p-3 rounded-xl border text-left cursor-pointer transition-colors"
                          style={{
                            backgroundColor: active
                              ? 'var(--bg-elevated)'
                              : 'transparent',
                            borderColor: active
                              ? 'var(--accent)'
                              : 'var(--border-subtle)',
                          }}
                        >
                          <div className="text-sm font-medium">{p.name}</div>
                          <div
                            className="text-xs mt-0.5"
                            style={{ color: 'var(--text-muted)' }}
                          >
                            {p.desc}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </section>

                <div>
                  <label htmlFor="cfg-url" className="block text-xs font-medium mb-1">
                    OpenAI-compatible Base URL
                  </label>
                  <input
                    id="cfg-url"
                    type="url"
                    required
                    value={baseUrl}
                    onChange={(e) => {
                      setBaseUrl(e.target.value);
                      setSavedNotice(false);
                      onClearModels();
                    }}
                    placeholder="http://127.0.0.1:11434/v1"
                    className="w-full px-3 py-2 rounded-lg border text-sm"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  />
                </div>

                <div>
                  <div className="flex items-center justify-between gap-2 mb-1">
                    <label htmlFor="cfg-model" className="text-xs font-medium">
                      Primary Model
                    </label>
                    <button
                      type="button"
                      onClick={() =>
                        onFetchModels({
                          baseUrl: baseUrl.trim(),
                          apiKey: apiKey.trim() || undefined,
                        })
                      }
                      disabled={fetchingModels}
                      className="inline-flex items-center gap-1 text-xs font-medium cursor-pointer min-h-[26px] px-2 rounded border"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      <RefreshCw
                        className={`w-3 h-3 ${fetchingModels ? 'animate-spin' : ''}`}
                        aria-hidden="true"
                      />
                      <span>{fetchingModels ? 'Loading…' : 'Load models'}</span>
                    </button>
                  </div>
                  <input
                    id="cfg-model"
                    type="text"
                    required
                    list="dashboard-models-list"
                    value={model}
                    onChange={(e) => {
                      setModel(e.target.value);
                      setSavedNotice(false);
                    }}
                    placeholder="Bonsai-2:2b"
                    className="w-full px-3 py-2 rounded-lg border text-sm"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  />
                  <datalist id="dashboard-models-list">
                    {availableModels.map((m) => (
                      <option key={m} value={m} />
                    ))}
                  </datalist>
                  {modelsError && (
                    <p
                      className="text-[11px] mt-1 m-0"
                      style={{ color: 'var(--status-error)' }}
                    >
                      Could not list models: {modelsError}
                    </p>
                  )}
                  {availableModels.length > 0 && (
                    <div className="flex flex-wrap gap-1.5 mt-2">
                      {availableModels.slice(0, 12).map((m) => (
                        <button
                          key={m}
                          type="button"
                          onClick={() => void handleSelectModelChip(m)}
                          className="px-2.5 py-1 rounded-md text-[11px] border cursor-pointer min-h-[26px]"
                          style={{
                            backgroundColor:
                              model === m ? 'var(--accent)' : 'var(--bg-elevated)',
                            color:
                              model === m
                                ? 'var(--accent-contrast)'
                                : 'var(--text-primary)',
                            borderColor:
                              model === m
                                ? 'var(--accent)'
                                : 'var(--border-subtle)',
                          }}
                        >
                          {m}
                        </button>
                      ))}
                    </div>
                  )}
                </div>

                <div>
                  <label htmlFor="cfg-key" className="block text-xs font-medium mb-1">
                    API Key
                  </label>
                  <p
                    className="text-[11px] mt-0 mb-1.5"
                    style={{ color: 'var(--text-muted)' }}
                  >
                    Current: {config?.masked_api_key ?? '(unset)'} — leave blank to keep existing key
                  </p>
                  <div className="flex gap-2">
                    <input
                      id="cfg-key"
                      type={showKey ? 'text' : 'password'}
                      autoComplete="off"
                      value={apiKey}
                      onChange={(e) => {
                        setApiKey(e.target.value);
                        setSavedNotice(false);
                      }}
                      placeholder="Enter new API key (optional)"
                      className="flex-1 px-3 py-2 rounded-lg border text-sm"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    />
                    <button
                      type="button"
                      onClick={() => setShowKey((v) => !v)}
                      aria-label={showKey ? 'Hide API key' : 'Show API key'}
                      className="inline-flex items-center justify-center px-3 rounded-lg border cursor-pointer min-w-[40px] min-h-[38px]"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      {showKey ? (
                        <EyeOff className="w-4 h-4" aria-hidden="true" />
                      ) : (
                        <Eye className="w-4 h-4" aria-hidden="true" />
                      )}
                    </button>
                  </div>
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-4">
                  <div>
                    <label htmlFor="cfg-fallbacks" className="block text-xs font-medium mb-1">
                      Fallback Models
                    </label>
                    <input
                      id="cfg-fallbacks"
                      type="text"
                      value={fallbacks}
                      onChange={(e) => {
                        setFallbacks(e.target.value);
                        setSavedNotice(false);
                      }}
                      placeholder="comma-separated"
                      className="w-full px-3 py-2 rounded-lg border text-sm"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    />
                  </div>

                  <div>
                    <div className="flex items-center justify-between mb-1">
                      <label htmlFor="cfg-temp" className="text-xs font-medium">
                        Temperature
                      </label>
                      <span className="text-xs tabular-nums" style={{ color: 'var(--text-muted)' }}>
                        {temperature}
                      </span>
                    </div>
                    <input
                      id="cfg-temp"
                      type="range"
                      min="0"
                      max="2"
                      step="0.1"
                      value={temperature}
                      onChange={(e) => {
                        setTemperature(e.target.value);
                        setSavedNotice(false);
                      }}
                      className="w-full mt-2"
                    />
                  </div>
                </div>
              </div>
            ) : activeTab === 'chat' ? (
              <div className="space-y-5">
                <div className="flex items-center justify-between gap-4 py-2 border-b" style={{ borderColor: 'var(--border-subtle)' }}>
                  <div>
                    <label htmlFor="cfg-history" className="block text-sm font-medium">
                      History turns
                    </label>
                    <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                      Max recent turns forwarded to the model per request.
                    </p>
                  </div>
                  <input
                    id="cfg-history"
                    type="number"
                    min="0"
                    max="100"
                    value={historyTurns}
                    onChange={(e) => {
                      setHistoryTurns(e.target.value);
                      setSavedNotice(false);
                    }}
                    className="w-24 px-3 py-1.5 rounded-lg border text-sm text-right"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  />
                </div>

                <div>
                  <div className="flex items-center justify-between gap-2 mb-1.5">
                    <label htmlFor="cfg-system" className="text-sm font-medium">
                      System prompt
                    </label>
                    <button
                      type="button"
                      onClick={() => {
                        setSystemPrompt(
                          'You are LightBot, a minimal, clear AI assistant.\nGive short, direct answers in plain simple English unless asked for more detail.',
                        );
                        setSavedNotice(false);
                      }}
                      className="text-xs px-2.5 py-1 rounded border cursor-pointer min-h-[28px]"
                      style={{
                        borderColor: 'var(--border-subtle)',
                        color: 'var(--text-muted)',
                      }}
                    >
                      Reset default
                    </button>
                  </div>
                  <textarea
                    id="cfg-system"
                    rows={6}
                    value={systemPrompt}
                    onChange={(e) => {
                      setSystemPrompt(e.target.value);
                      setSavedNotice(false);
                    }}
                    className="w-full px-3 py-2.5 rounded-xl border text-sm leading-relaxed"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                      color: 'var(--text-primary)',
                    }}
                  />
                </div>

                {config && (
                  <p className="text-[11px] m-0 break-all" style={{ color: 'var(--text-muted)' }}>
                    Persisted config: {config.config_file_path}
                  </p>
                )}
              </div>
            ) : activeTab === 'shortcuts' ? (
              <div className="space-y-2">
                {[
                  {
                    action: 'Send message',
                    keys:
                      prefs.sendShortcut === 'cmd-enter'
                        ? 'Cmd/Ctrl + Enter'
                        : 'Enter',
                  },
                  {
                    action: 'Insert newline in composer',
                    keys:
                      prefs.sendShortcut === 'cmd-enter'
                        ? 'Enter'
                        : 'Shift + Enter',
                  },
                  { action: 'Toggle sidebar', keys: 'Cmd/Ctrl + B' },
                  { action: 'Open settings dashboard', keys: 'Cmd/Ctrl + ,' },
                  { action: 'Close settings or popover', keys: 'Esc' },
                ].map((row) => (
                  <div
                    key={row.action}
                    className="flex items-center justify-between gap-4 py-2.5 border-b"
                    style={{ borderColor: 'var(--border-subtle)' }}
                  >
                    <span className="text-sm">{row.action}</span>
                    <kbd
                      className="px-2.5 py-1 rounded-md text-xs font-mono border"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-strong)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      {row.keys}
                    </kbd>
                  </div>
                ))}
              </div>
            ) : (
              <div
                className="p-5 rounded-xl border"
                style={{
                  backgroundColor: 'var(--bg-elevated)',
                  borderColor: 'var(--border-subtle)',
                }}
              >
                <div className="text-sm font-medium mb-1">
                  {upcomingMeta?.label} (Upcoming)
                </div>
                <p
                  className="text-xs m-0 leading-relaxed"
                  style={{ color: 'var(--text-muted)' }}
                >
                  This section is reserved for the next milestones once the core chat, streaming thinking process, and settings are finalized.
                </p>
              </div>
            )}
          </div>

          {(activeTab === 'models' || activeTab === 'chat') && (
            <div
              className="flex items-center justify-between gap-3 px-7 py-3.5 border-t shrink-0"
              style={{
                backgroundColor: 'var(--bg-surface)',
                borderColor: 'var(--border-subtle)',
              }}
            >
              <div className="text-xs">
                {savedNotice ? (
                  <span style={{ color: 'var(--status-success)' }}>
                    Saved to config.json
                  </span>
                ) : hasBackendEdits ? (
                  <span style={{ color: 'var(--text-muted)' }}>
                    Unsaved changes
                  </span>
                ) : (
                  <span style={{ color: 'var(--text-muted)' }}>
                    Synced with backend
                  </span>
                )}
              </div>

              <div className="flex items-center gap-2">
                <button
                  type="submit"
                  disabled={saving}
                  className="px-4 py-1.5 rounded-lg text-xs font-semibold cursor-pointer min-h-[34px] disabled:opacity-50"
                  style={{
                    backgroundColor: 'var(--accent)',
                    color: 'var(--accent-contrast)',
                  }}
                >
                  {saving ? 'Saving…' : 'Save settings'}
                </button>
              </div>
            </div>
          )}
        </form>
      </div>
    </dialog>
  );
}
