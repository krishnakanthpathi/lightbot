export type PresetName = 'ollama' | 'groq' | 'openrouter' | 'openai';

export type ThemePreference = 'system' | 'dark' | 'light';

export type ContrastPreference = 'default' | 'strong';

export type FontFamilyPreference = 'inter' | 'system' | 'mono';

export type FontSizePreference = 12 | 13 | 14 | 15 | 16;

export type ConversationStepsPreference = 'default' | 'verbose';

export type ConversationWidthPreference = 'narrow' | 'default' | 'wide' | 'fill';

export type DarkThemePreset =
  | 'monochrome'
  | 'default-dark'
  | 'dracula'
  | 'everforest'
  | 'github-dark'
  | 'one-dark'
  | 'custom';

export type LightThemePreset =
  | 'default-light'
  | 'everforest-light'
  | 'github-light'
  | 'custom';

export type SendShortcut = 'enter' | 'cmd-enter';

export type MessageDensity = 'comfortable' | 'compact';

export interface ThemeColors {
  background: string;
  foreground: string;
  accent: string;
}

export interface UiPreferences {
  theme: ThemePreference;
  contrast: ContrastPreference;
  fontFamily: FontFamilyPreference;
  fontSize: FontSizePreference;
  conversationSteps: ConversationStepsPreference;
  conversationWidth: ConversationWidthPreference;
  darkThemePreset: DarkThemePreset;
  darkThemeColors: ThemeColors;
  lightThemePreset: LightThemePreset;
  lightThemeColors: ThemeColors;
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
