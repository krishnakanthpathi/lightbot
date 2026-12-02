export type PresetName = 'ollama' | 'groq' | 'openrouter' | 'openai';

export type ThemePreference = 'system' | 'dark' | 'light';

export type SendShortcut = 'enter' | 'cmd-enter';

export type MessageDensity = 'comfortable' | 'compact';

export interface UiPreferences {
  theme: ThemePreference;
  sendShortcut: SendShortcut;
  defaultThoughtsOpen: boolean;
  autoScroll: boolean;
  density: MessageDensity;
  sidebarOpen: boolean;
}

export interface BotConfig {
  openai_base_url: string;
  openai_model: string;
  masked_api_key: string;
  has_api_key: boolean;
  fallback_models: string[];
  temperature: number;
  history_turns: number;
  system_prompt: string;
  bind_addr: string;
  config_file_path: string;
  config_source: string;
  presets: PresetName[];
}

export interface ConfigPatch {
  preset?: PresetName;
  openai_base_url?: string;
  openai_model?: string;
  openai_api_key?: string;
  fallback_models?: string[];
  temperature?: number;
  history_turns?: number;
  system_prompt?: string;
}
