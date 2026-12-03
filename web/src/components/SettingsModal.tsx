import {
  ChevronDown,
  Cpu,
  Database,
  Eye,
  EyeOff,
  Keyboard,
  MessageSquareText,
  Monitor,
  Moon,
  Palette,
  Plug,
  RefreshCw,
  Search,
  SlidersHorizontal,
  Sparkles,
  Sun,
  Wrench,
  X,
} from 'lucide-react';
import { type FormEvent, useEffect, useMemo, useRef, useState } from 'react';
import type { ModelsLookupOptions, ModelsLookupResult } from '../hooks/useConfig';
import {
  DARK_THEME_PRESETS,
  LIGHT_THEME_PRESETS,
} from '../hooks/usePreferences';
import {
  type BotConfig,
  type ConfigPatch,
  type ContrastPreference,
  type ConversationStepsPreference,
  type ConversationWidthPreference,
  type DarkThemePreset,
  type FontFamilyPreference,
  type FontSizePreference,
  type LightThemePreset,
  type McpRefreshResult,
  type McpServerConfigPayload,
  type MessageDensity,
  type ModelCapabilities,
  PERMISSION_PRESETS,
  type PermissionPreset,
  type PresetName,
  QUESTION_BOX_MULTI_HINT,
  QUESTION_BOX_PROMPT_HINT,
  type SendShortcut,
  type ThemeColors,
  type ThemePreference,
  type ToolsPatch,
  type ToolsStateResponse,
  type UiPreferences,
} from '../types/config';
import { CodeViewer } from './CodeViewer';
import { EndpointOverrideSection } from './EndpointOverrideSection';
import { ToolsSettingsTab } from './ToolsSettingsTab';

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
  modelCapabilities: Record<string, ModelCapabilities>;
  modelsError: string | null;
  fetchingModels: boolean;
  prefs: UiPreferences;
  effectiveIsDark: boolean;
  onUpdatePref: <K extends keyof UiPreferences>(
    key: K,
    value: UiPreferences[K],
  ) => void;
  onSelectDarkPreset: (preset: Exclude<DarkThemePreset, 'custom'>) => void;
  onSelectLightPreset: (preset: Exclude<LightThemePreset, 'custom'>) => void;
  onUpdateThemeColor: (
    mode: 'dark' | 'light',
    key: keyof ThemeColors,
    hex: string,
  ) => void;
  onClearAllChats: () => void;
  onFetchModels: (opts?: ModelsLookupOptions) => void;
  onLookupModels: (opts?: ModelsLookupOptions) => Promise<ModelsLookupResult>;
  onClearModels: () => void;
  onSaveConfig: (patch: ConfigPatch) => Promise<BotConfig>;
  toolsState: ToolsStateResponse | null;
  toolsLoading: boolean;
  toolsSaving: boolean;
  toolsError: string | null;
  onRefreshTools: () => Promise<void>;
  onUpdateTools: (patch: ToolsPatch) => Promise<ToolsStateResponse>;
  onRefreshMcp: (target: {
    id?: string;
    server?: McpServerConfigPayload;
  }) => Promise<McpRefreshResult>;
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
    subtitle: "Configure the assistant's visual theme and display preferences.",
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
  {
    id: 'tools',
    label: 'Tools',
    subtitle: 'Configure prebuilt tools, workspace scope, approval, and MCP servers.',
    icon: Wrench,
  },
];

const UPCOMING_NAV: Array<{
  id: SettingsTab;
  label: string;
  step: string;
  icon: typeof Wrench;
}> = [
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
    title: 'Conversation steps',
    description: 'Default or verbose detail shown during a conversation',
  },
  {
    tab: 'appearance',
    tabLabel: 'Appearance',
    title: 'Theme & Contrast',
    description: 'System, Light, or Dark mode plus Default or Strong contrast',
  },
  {
    tab: 'appearance',
    tabLabel: 'Appearance',
    title: 'Font & Font size',
    description: 'UI font family and base text size (12px–16px)',
  },
  {
    tab: 'appearance',
    tabLabel: 'Appearance',
    title: 'Dark Theme & Light Theme',
    description:
      'Preset (Monochrome, Dracula, Everforest, GitHub, One Dark), Background, Foreground, Accent, and Code Preview',
  },
  {
    tab: 'appearance',
    tabLabel: 'Appearance',
    title: 'Conversation width',
    description:
      'Advanced Settings: Narrow, Default, Wide, or Fill layout width',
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
    title: 'Vision model (Images)',
    description: 'Dedicated vision model, primary vision toggle, and optional custom URL/key',
  },
  {
    tab: 'models',
    tabLabel: 'Models',
    title: 'Voice input model (STT / Whisper)',
    description: 'Speech-to-text transcription model and optional custom URL/key',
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
    tab: 'general',
    tabLabel: 'General',
    title: 'Global Permissions & Permission preset',
    description: 'Request Review, Default, Auto, or Turbo tool approval rules',
  },
  {
    tab: 'chat',
    tabLabel: 'Chat & Prompt',
    title: 'System prompt & Question Box hint',
    description: 'Base instruction sent before conversation messages, including ask_question guidance',
  },
  {
    tab: 'shortcuts',
    tabLabel: 'Shortcuts',
    title: 'Keyboard shortcuts',
    description: 'Toggle sidebar, open settings, send message, close modal',
  },
  {
    tab: 'tools',
    tabLabel: 'Tools',
    title: 'Prebuilt tools & per-tool toggles',
    description: 'Enable or disable Files, Terminal, Web, and Utility tools individually',
  },
  {
    tab: 'tools',
    tabLabel: 'Tools',
    title: 'MCP servers & individual MCP tools',
    description: 'Connect stdio or HTTP MCP servers, refresh tool lists, and switch tools on/off',
  },
  {
    tab: 'tools',
    tabLabel: 'Tools',
    title: 'Workspace directory & tool approval',
    description: 'Set workspace root folder and confirmation prompt for file edits/commands',
  },
];

export function SettingsModal({
  open,
  initialTab = 'general',
  config,
  availableModels,
  modelCapabilities,
  modelsError,
  fetchingModels,
  prefs,
  effectiveIsDark,
  onUpdatePref,
  onSelectDarkPreset,
  onSelectLightPreset,
  onUpdateThemeColor,
  onClearAllChats,
  onFetchModels,
  onLookupModels,
  onClearModels,
  onSaveConfig,
  toolsState,
  toolsLoading,
  toolsSaving,
  toolsError,
  onRefreshTools,
  onUpdateTools,
  onRefreshMcp,
  onClose,
}: SettingsModalProps) {
  const dialogRef = useRef<HTMLDialogElement>(null);
  const pointerDownOutsideRef = useRef(false);

  const [activeTab, setActiveTab] = useState<SettingsTab>(initialTab);
  const [searchQuery, setSearchQuery] = useState('');
  const [confirmClearChats, setConfirmClearChats] = useState(false);

  const activeThemeMode: 'dark' | 'light' = effectiveIsDark ? 'dark' : 'light';
  const activeThemeTitle = effectiveIsDark ? 'Dark Theme' : 'Light Theme';
  const activePresetValue = effectiveIsDark
    ? prefs.darkThemePreset
    : prefs.lightThemePreset;
  const activeThemeColors = effectiveIsDark
    ? prefs.darkThemeColors
    : prefs.lightThemeColors;
  const activeThemePresets = effectiveIsDark
    ? Object.entries(DARK_THEME_PRESETS)
    : Object.entries(LIGHT_THEME_PRESETS);

  const handleSelectActivePreset = (value: string) => {
    if (value === 'custom') return;
    if (effectiveIsDark) {
      onSelectDarkPreset(value as Exclude<DarkThemePreset, 'custom'>);
    } else {
      onSelectLightPreset(value as Exclude<LightThemePreset, 'custom'>);
    }
  };

  const [baseUrl, setBaseUrl] = useState('');
  const [model, setModel] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [showKey, setShowKey] = useState(false);
  const [primaryModelVision, setPrimaryModelVision] = useState(false);
  const [visionModel, setVisionModel] = useState('');
  const [visionBaseUrl, setVisionBaseUrl] = useState('');
  const [visionApiKey, setVisionApiKey] = useState('');
  const [clearVisionKey, setClearVisionKey] = useState(false);
  const [voiceModel, setVoiceModel] = useState('');
  const [voiceBaseUrl, setVoiceBaseUrl] = useState('');
  const [voiceApiKey, setVoiceApiKey] = useState('');
  const [clearVoiceKey, setClearVoiceKey] = useState(false);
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
      void onRefreshTools();
      if (config) {
        setBaseUrl(config.openai_base_url ?? '');
        setModel(config.openai_model ?? '');
        setApiKey('');
        setPrimaryModelVision(Boolean(config.primary_model_vision));
        setVisionModel(config.vision_model ?? '');
        setVisionBaseUrl(config.vision_base_url ?? '');
        setVisionApiKey('');
        setClearVisionKey(false);
        setVoiceModel(config.voice_model ?? '');
        setVoiceBaseUrl(config.voice_base_url ?? '');
        setVoiceApiKey('');
        setClearVoiceKey(false);
        setFallbacks((config.fallback_models ?? []).join(', '));
        setTemperature(String(Number((config.temperature ?? 0.2).toFixed(2))));
        setHistoryTurns(String(config.history_turns ?? 12));
        setSystemPrompt(config.system_prompt ?? '');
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
    const presetVision = presetId === 'openai';
    setBaseUrl(preset.url);
    setModel(preset.model);
    setPrimaryModelVision(presetVision);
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
        primary_model_vision: presetVision,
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
    const detected = modelCapabilities[selectedModel]?.vision;
    const nextPrimaryVision =
      detected !== undefined
        ? detected
        : selectedModel === model
          ? primaryModelVision
          : false;
    setModel(selectedModel);
    setPrimaryModelVision(nextPrimaryVision);
    setSavedNotice(false);
    setSaveError(null);
    setSaving(true);
    try {
      await onSaveConfig({
        openai_base_url: baseUrl.trim(),
        openai_model: selectedModel,
        primary_model_vision: nextPrimaryVision,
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
        primary_model_vision: primaryModelVision,
        vision_model: visionModel.trim(),
        vision_base_url: visionBaseUrl.trim(),
        ...(clearVisionKey
          ? { clear_vision_api_key: true }
          : visionApiKey.trim()
            ? { vision_api_key: visionApiKey.trim() }
            : {}),
        voice_model: voiceModel.trim(),
        voice_base_url: voiceBaseUrl.trim(),
        ...(clearVoiceKey
          ? { clear_voice_api_key: true }
          : voiceApiKey.trim()
            ? { voice_api_key: voiceApiKey.trim() }
            : {}),
        fallback_models: fallbacks
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean),
        temperature: Number.isFinite(parsedTemp) ? parsedTemp : 0.2,
        history_turns: Number.isFinite(parsedTurns) ? parsedTurns : 12,
        system_prompt: systemPrompt,
      });
      setApiKey('');
      setVisionApiKey('');
      setClearVisionKey(false);
      setVoiceApiKey('');
      setClearVoiceKey(false);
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
    const savedTemp = String(Number((config.temperature ?? 0.2).toFixed(2)));
    return (
      (baseUrl ?? '').trim() !== (config.openai_base_url ?? '') ||
      (model ?? '').trim() !== (config.openai_model ?? '') ||
      (apiKey ?? '').trim().length > 0 ||
      primaryModelVision !== Boolean(config.primary_model_vision) ||
      (visionModel ?? '').trim() !== (config.vision_model ?? '') ||
      (visionBaseUrl ?? '').trim() !== (config.vision_base_url ?? '') ||
      (visionApiKey ?? '').trim().length > 0 ||
      clearVisionKey ||
      (voiceModel ?? '').trim() !== (config.voice_model ?? '') ||
      (voiceBaseUrl ?? '').trim() !== (config.voice_base_url ?? '') ||
      (voiceApiKey ?? '').trim().length > 0 ||
      clearVoiceKey ||
      fallbacks !== (config.fallback_models ?? []).join(', ') ||
      temperature !== savedTemp ||
      historyTurns !== String(config.history_turns ?? 12) ||
      systemPrompt !== (config.system_prompt ?? '')
    );
  }, [
    config,
    baseUrl,
    model,
    apiKey,
    primaryModelVision,
    visionModel,
    visionBaseUrl,
    visionApiKey,
    clearVisionKey,
    voiceModel,
    voiceBaseUrl,
    voiceApiKey,
    clearVoiceKey,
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
                    Global Permissions
                  </h2>

                  <div className="flex flex-wrap items-center justify-between gap-4 py-2 border-b" style={{ borderColor: 'var(--border-subtle)' }}>
                    <div>
                      <label htmlFor="global-permission-preset" className="text-sm font-medium">
                        Permission preset
                      </label>
                      <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Controls the actions the agent can take (`ask_question` always asks in chat).
                      </p>
                    </div>
                    <select
                      id="global-permission-preset"
                      value={toolsState?.config.permission_preset ?? 'default'}
                      disabled={toolsSaving || !toolsState}
                      onChange={(e) =>
                        void onUpdateTools({
                          permission_preset: e.target.value as PermissionPreset,
                        })
                      }
                      className="px-3 py-1.5 rounded-lg border text-xs font-medium cursor-pointer min-h-[32px]"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-strong)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      {PERMISSION_PRESETS.map((p) => (
                        <option key={p.value} value={p.value}>
                          {p.label}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="flex items-center justify-between gap-4 py-2 border-b" style={{ borderColor: 'var(--border-subtle)' }}>
                    <div>
                      <div className="text-sm font-medium">Tool permissions &amp; Question Box</div>
                      <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                        Configure file/terminal tools, `ask_question`, and MCP servers.
                      </p>
                    </div>
                    <button
                      type="button"
                      onClick={() => setActiveTab('tools')}
                      className="px-3 py-1.5 rounded-lg border text-xs font-medium cursor-pointer min-h-[30px]"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-strong)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      Open
                    </button>
                  </div>
                </section>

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
                        Expand thinking steps while streaming (collapses when finished), or keep collapsed.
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
                {/* Chat display group */}
                <section className="space-y-2">
                  <h2 className="text-xs font-semibold m-0" style={{ color: 'var(--text-primary)' }}>
                    Chat
                  </h2>
                  <div
                    className="rounded-xl border divide-y"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                    }}
                  >
                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <div>
                        <div className="text-sm font-medium">Conversation steps</div>
                        <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                          Choose how much detail is shown during a conversation.
                        </p>
                      </div>
                      {renderSegmented<ConversationStepsPreference>(
                        [
                          { value: 'default', label: 'Default' },
                          { value: 'verbose', label: 'Verbose' },
                        ],
                        prefs.conversationSteps,
                        (val) => onUpdatePref('conversationSteps', val),
                      )}
                    </div>

                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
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
                  </div>
                </section>

                {/* Appearance group */}
                <section className="space-y-2">
                  <h2 className="text-xs font-semibold m-0" style={{ color: 'var(--text-primary)' }}>
                    Appearance
                  </h2>
                  <div
                    className="rounded-xl border divide-y"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                    }}
                  >
                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <span className="text-sm font-medium">Theme</span>
                      <div
                        className="inline-flex rounded-lg p-0.5 border"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-subtle)',
                        }}
                      >
                        {(
                          [
                            { id: 'system', label: 'System theme', Icon: Monitor },
                            { id: 'light', label: 'Light theme', Icon: Sun },
                            { id: 'dark', label: 'Dark theme', Icon: Moon },
                          ] as Array<{
                            id: ThemePreference;
                            label: string;
                            Icon: typeof Monitor;
                          }>
                        ).map(({ id, label, Icon }) => {
                          const selected = prefs.theme === id;
                          return (
                            <button
                              key={id}
                              type="button"
                              aria-label={label}
                              aria-pressed={selected}
                              onClick={() => onUpdatePref('theme', id)}
                              className="inline-flex items-center justify-center rounded-md w-8 h-7 cursor-pointer transition-colors"
                              style={{
                                backgroundColor: selected
                                  ? 'var(--bg-elevated)'
                                  : 'transparent',
                                color: selected
                                  ? 'var(--text-primary)'
                                  : 'var(--text-muted)',
                                border: selected
                                  ? '1px solid var(--border-strong)'
                                  : '1px solid transparent',
                              }}
                            >
                              <Icon className="w-3.5 h-3.5" aria-hidden="true" />
                            </button>
                          );
                        })}
                      </div>
                    </div>

                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <span className="text-sm font-medium">Contrast</span>
                      {renderSegmented<ContrastPreference>(
                        [
                          { value: 'default', label: 'Default' },
                          { value: 'strong', label: 'Strong' },
                        ],
                        prefs.contrast,
                        (val) => onUpdatePref('contrast', val),
                      )}
                    </div>

                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <label htmlFor="app-font-select" className="text-sm font-medium">
                        Font
                      </label>
                      <select
                        id="app-font-select"
                        value={prefs.fontFamily}
                        onChange={(e) =>
                          onUpdatePref(
                            'fontFamily',
                            e.target.value as FontFamilyPreference,
                          )
                        }
                        className="px-3 py-1.5 rounded-lg border text-xs min-h-[32px] min-w-[140px]"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-strong)',
                          color: 'var(--text-primary)',
                        }}
                      >
                        <option value="inter">Inter</option>
                        <option value="system">System Sans</option>
                        <option value="mono">Monospace</option>
                      </select>
                    </div>

                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <label htmlFor="app-font-size-select" className="text-sm font-medium">
                        Font size
                      </label>
                      <select
                        id="app-font-size-select"
                        value={String(prefs.fontSize)}
                        onChange={(e) =>
                          onUpdatePref(
                            'fontSize',
                            Number(e.target.value) as FontSizePreference,
                          )
                        }
                        className="px-3 py-1.5 rounded-lg border text-xs min-h-[32px] min-w-[140px]"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-strong)',
                          color: 'var(--text-primary)',
                        }}
                      >
                        {[12, 13, 14, 15, 16].map((sz) => (
                          <option key={sz} value={String(sz)}>
                            {sz}px
                          </option>
                        ))}
                      </select>
                    </div>
                  </div>
                </section>

                {/* Dark Theme / Light Theme group */}
                <section className="space-y-2">
                  <h2 className="text-xs font-semibold m-0" style={{ color: 'var(--text-primary)' }}>
                    {activeThemeTitle}
                  </h2>
                  <div
                    className="rounded-xl border divide-y"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--border-subtle)',
                    }}
                  >
                    <div
                      className="flex items-center justify-between gap-4 px-4 py-3"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <label htmlFor="app-theme-preset" className="text-sm font-medium">
                        Preset
                      </label>
                      <select
                        id="app-theme-preset"
                        value={activePresetValue}
                        onChange={(e) => handleSelectActivePreset(e.target.value)}
                        className="px-3 py-1.5 rounded-lg border text-xs min-h-[32px] min-w-[140px]"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-strong)',
                          color: 'var(--text-primary)',
                        }}
                      >
                        {activeThemePresets.map(([key, def]) => (
                          <option key={key} value={key}>
                            {def.label}
                          </option>
                        ))}
                        {activePresetValue === 'custom' && (
                          <option value="custom">Custom</option>
                        )}
                      </select>
                    </div>

                    {(
                      [
                        {
                          key: 'background',
                          id: 'app-color-bg',
                          label: 'Background',
                          value: activeThemeColors.background,
                        },
                        {
                          key: 'foreground',
                          id: 'app-color-fg',
                          label: 'Foreground',
                          value: activeThemeColors.foreground,
                        },
                        {
                          key: 'accent',
                          id: 'app-color-accent',
                          label: 'Accent',
                          value: activeThemeColors.accent,
                        },
                      ] as Array<{
                        key: keyof ThemeColors;
                        id: string;
                        label: string;
                        value: string;
                      }>
                    ).map((item) => (
                      <div
                        key={item.key}
                        className="flex items-center justify-between gap-4 px-4 py-3"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        <label htmlFor={item.id} className="text-sm font-medium">
                          {item.label}
                        </label>
                        <label
                          htmlFor={item.id}
                          className="inline-flex items-center gap-2 px-2.5 py-1 rounded-lg border text-xs font-mono cursor-pointer min-h-[32px]"
                          style={{
                            backgroundColor: 'var(--bg-surface)',
                            borderColor: 'var(--border-strong)',
                            color: 'var(--text-primary)',
                          }}
                        >
                          <input
                            id={item.id}
                            type="color"
                            value={item.value}
                            onChange={(e) =>
                              onUpdateThemeColor(
                                activeThemeMode,
                                item.key,
                                e.target.value,
                              )
                            }
                            className="w-4 h-4 p-0 border-0 bg-transparent cursor-pointer rounded"
                          />
                          <span>{item.value}</span>
                        </label>
                      </div>
                    ))}

                    <details
                      className="thought-details px-4 py-2.5"
                      style={{ borderColor: 'var(--border-subtle)' }}
                    >
                      <summary
                        className="inline-flex items-center gap-1.5 text-xs font-medium select-none min-h-[28px]"
                        style={{ color: 'var(--text-muted)' }}
                      >
                        <span>Code Preview</span>
                        <ChevronDown
                          className="thought-chevron w-3.5 h-3.5"
                          aria-hidden="true"
                        />
                      </summary>
                      <div className="pt-2">
                        <CodeViewer
                          language="python"
                          code={`def greet(name: str, count: int = 1) -> str:\n    # Live code theme preview\n    return f"Hello {name}!" * count`}
                        />
                      </div>
                    </details>
                  </div>
                </section>

                {/* Advanced Settings (Chat Layout) */}
                <details open className="thought-details space-y-2.5">
                  <summary
                    className="inline-flex items-center gap-1.5 text-xs font-medium select-none cursor-pointer min-h-[28px]"
                    style={{ color: 'var(--text-muted)' }}
                  >
                    <span>Advanced Settings</span>
                    <ChevronDown
                      className="thought-chevron w-3.5 h-3.5"
                      aria-hidden="true"
                    />
                  </summary>
                  <div className="space-y-2 pt-1">
                    <h2 className="text-xs font-semibold m-0" style={{ color: 'var(--text-primary)' }}>
                      Chat Layout
                    </h2>
                    <div
                      className="rounded-xl border divide-y"
                      style={{
                        backgroundColor: 'var(--bg-elevated)',
                        borderColor: 'var(--border-subtle)',
                      }}
                    >
                      <div
                        className="flex flex-wrap items-center justify-between gap-4 px-4 py-3"
                        style={{ borderColor: 'var(--border-subtle)' }}
                      >
                        <div>
                          <div className="text-sm font-medium">Conversation width</div>
                          <p className="text-xs m-0 mt-0.5" style={{ color: 'var(--text-muted)' }}>
                            Configure the maximum width of the conversation panel.
                          </p>
                        </div>
                        {renderSegmented<ConversationWidthPreference>(
                          [
                            { value: 'narrow', label: 'Narrow' },
                            { value: 'default', label: 'Default' },
                            { value: 'wide', label: 'Wide' },
                            { value: 'fill', label: 'Fill' },
                          ],
                          prefs.conversationWidth,
                          (val) => onUpdatePref('conversationWidth', val),
                        )}
                      </div>
                    </div>
                  </div>
                </details>
              </div>
            ) : activeTab === 'models' ? (
              <div className="space-y-5">
                {config && config.supports_multimodal === false && (
                  <div
                    role="alert"
                    className="px-3.5 py-2.5 rounded-xl border text-xs"
                    style={{
                      backgroundColor: 'var(--bg-elevated)',
                      borderColor: 'var(--status-error)',
                      color: 'var(--status-error)',
                    }}
                  >
                    The running LightBot backend is an older build without vision &amp; voice support. Restart the backend with <code>cargo run -- serve</code> to apply these settings.
                  </div>
                )}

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
                      const nextModel = e.target.value;
                      setModel(nextModel);
                      const detected = modelCapabilities[nextModel.trim()]?.vision;
                      if (detected !== undefined) {
                        setPrimaryModelVision(detected);
                      }
                      setSavedNotice(false);
                    }}
                    placeholder="Bonsai-2:2b"
                    autoCorrect="off"
                    autoCapitalize="none"
                    spellCheck={false}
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
                      {availableModels.slice(0, 12).map((m) => {
                        const supportsVision = modelCapabilities[m]?.vision === true;
                        return (
                          <button
                            key={m}
                            type="button"
                            onClick={() => void handleSelectModelChip(m)}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-[11px] border cursor-pointer min-h-[26px]"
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
                            <span>{m}</span>
                            {supportsVision && (
                              <span className="opacity-75 text-[10px]">· Vision</span>
                            )}
                          </button>
                        );
                      })}
                    </div>
                  )}

                  <div className="mt-2.5">
                    <div className="flex items-center gap-2">
                      <input
                        id="cfg-primary-vision"
                        type="checkbox"
                        checked={primaryModelVision}
                        onChange={(e) => {
                          setPrimaryModelVision(e.target.checked);
                          setSavedNotice(false);
                        }}
                        aria-describedby="cfg-primary-vision-help"
                        className="w-4 h-4 cursor-pointer"
                      />
                      <label
                        htmlFor="cfg-primary-vision"
                        className="text-xs font-medium cursor-pointer"
                      >
                        Primary model supports vision (images)
                      </label>
                      {modelCapabilities[model.trim()]?.vision !== undefined && (
                        <span
                          className="text-[11px] px-1.5 py-0.5 rounded border"
                          style={{
                            borderColor: 'var(--border-subtle)',
                            color: 'var(--text-muted)',
                          }}
                        >
                          {modelCapabilities[model.trim()]?.vision
                            ? 'Detected: Vision'
                            : 'Detected: Text-only'}
                        </span>
                      )}
                    </div>
                    <p
                      id="cfg-primary-vision-help"
                      className="text-[11px] mt-1 m-0"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      Auto-detected on OpenRouter and Ollama. Enable manually for OpenAI, Groq, or custom vision models if no separate Vision model is configured below.
                    </p>
                  </div>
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

                <EndpointOverrideSection
                  idPrefix="vision"
                  title="Vision Model (Images)"
                  description="Optional dedicated model used automatically whenever a message contains images. Leave blank to use the Primary Model (when vision is enabled)."
                  modelLabel="Vision Model"
                  modelPlaceholder="e.g. llama-3.2-vision, qwen2.5vl:7b, gpt-4o-mini"
                  modelValue={visionModel}
                  onModelChange={(val) => {
                    setVisionModel(val);
                    setSavedNotice(false);
                  }}
                  baseUrlValue={visionBaseUrl}
                  onBaseUrlChange={(val) => {
                    setVisionBaseUrl(val);
                    setSavedNotice(false);
                  }}
                  apiKeyValue={visionApiKey}
                  onApiKeyChange={(val) => {
                    setVisionApiKey(val);
                    if (val.trim()) setClearVisionKey(false);
                    setSavedNotice(false);
                  }}
                  hasSavedKey={Boolean(config?.has_vision_api_key)}
                  maskedSavedKey={config?.masked_vision_api_key ?? '(unset)'}
                  clearKeyPending={clearVisionKey}
                  onToggleClearKey={() => {
                    setClearVisionKey((prev) => !prev);
                    setVisionApiKey('');
                    setSavedNotice(false);
                  }}
                  fallbackModels={availableModels}
                  fallbackCapabilities={modelCapabilities}
                  badgeForModel={(_, caps) => (caps?.vision ? 'Vision' : null)}
                  primaryBaseUrl={baseUrl}
                  primaryApiKey={apiKey}
                  onLookupModels={onLookupModels}
                />

                <EndpointOverrideSection
                  idPrefix="voice"
                  title="Voice Input Model (Speech-to-Text)"
                  description="Transcribes microphone audio via /audio/transcriptions before sending plain text to your chat model. Leave blank to keep voice input disabled."
                  modelLabel="Voice (STT) Model"
                  modelPlaceholder="e.g. whisper-large-v3-turbo, whisper-1"
                  modelValue={voiceModel}
                  onModelChange={(val) => {
                    setVoiceModel(val);
                    setSavedNotice(false);
                  }}
                  baseUrlValue={voiceBaseUrl}
                  onBaseUrlChange={(val) => {
                    setVoiceBaseUrl(val);
                    setSavedNotice(false);
                  }}
                  apiKeyValue={voiceApiKey}
                  onApiKeyChange={(val) => {
                    setVoiceApiKey(val);
                    if (val.trim()) setClearVoiceKey(false);
                    setSavedNotice(false);
                  }}
                  hasSavedKey={Boolean(config?.has_voice_api_key)}
                  maskedSavedKey={config?.masked_voice_api_key ?? '(unset)'}
                  clearKeyPending={clearVoiceKey}
                  onToggleClearKey={() => {
                    setClearVoiceKey((prev) => !prev);
                    setVoiceApiKey('');
                    setSavedNotice(false);
                  }}
                  fallbackModels={availableModels}
                  fallbackCapabilities={modelCapabilities}
                  badgeForModel={(id, caps) =>
                    caps?.audio || /whisper|transcribe/i.test(id) ? 'STT' : null
                  }
                  primaryBaseUrl={baseUrl}
                  primaryApiKey={apiKey}
                  onLookupModels={onLookupModels}
                />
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
                  <div className="flex flex-wrap items-center justify-between gap-2 mb-1.5">
                    <label htmlFor="cfg-system" className="text-sm font-medium">
                      System prompt
                    </label>
                    <div className="flex items-center gap-1.5">
                      {(() => {
                        const hasAskHint = systemPrompt.includes('ask_question');
                        const hasMultiHint = systemPrompt.includes('is_multi_select');
                        const hasFullHint = hasAskHint && hasMultiHint;
                        const hintToAppend = hasAskHint
                          ? QUESTION_BOX_MULTI_HINT
                          : QUESTION_BOX_PROMPT_HINT;
                        return (
                          <button
                            type="button"
                            disabled={hasFullHint}
                            onClick={() => {
                              setSystemPrompt((prev) =>
                                prev.trim()
                                  ? `${prev.trimEnd()}\n${hintToAppend}`
                                  : hintToAppend,
                              );
                              setSavedNotice(false);
                            }}
                            className="text-xs px-2.5 py-1 rounded border cursor-pointer min-h-[28px] disabled:opacity-50 disabled:cursor-default"
                            style={{
                              borderColor: 'var(--border-subtle)',
                              color: hasFullHint
                                ? 'var(--status-success)'
                                : 'var(--text-primary)',
                            }}
                          >
                            {hasFullHint
                              ? 'Question Box hint included'
                              : hasAskHint
                                ? 'Add multi-select hint'
                                : 'Add Question Box hint'}
                          </button>
                        );
                      })()}
                      <button
                        type="button"
                        onClick={() => {
                          setSystemPrompt(
                            `You are LightBot, a minimal, clear AI assistant.\nGive short, direct answers in plain simple English unless asked for more detail.\n${QUESTION_BOX_PROMPT_HINT}`,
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
                  <p className="text-[11px] m-0 mt-1.5" style={{ color: 'var(--text-muted)' }}>
                    Tip: Mention <code className="font-mono">ask_question</code> and <code className="font-mono">is_multi_select: true</code> here so the model opens single or multi-select Question Boxes instead of guessing.
                  </p>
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
            ) : activeTab === 'tools' ? (
              <ToolsSettingsTab
                toolsState={toolsState}
                loading={toolsLoading}
                saving={toolsSaving}
                error={toolsError}
                onRefreshAll={onRefreshTools}
                onUpdateTools={onUpdateTools}
                onRefreshMcp={onRefreshMcp}
              />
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
