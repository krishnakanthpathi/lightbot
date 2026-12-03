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

export interface ModelCapabilities {
  vision?: boolean;
  audio?: boolean;
}

export interface BotConfig {
  openai_base_url: string;
  openai_model: string;
  masked_api_key: string;
  has_api_key: boolean;
  primary_model_vision: boolean;
  vision_model: string;
  vision_base_url: string;
  masked_vision_api_key: string;
  has_vision_api_key: boolean;
  voice_model: string;
  voice_base_url: string;
  masked_voice_api_key: string;
  has_voice_api_key: boolean;
  fallback_models: string[];
  temperature: number;
  history_turns: number;
  system_prompt: string;
  bind_addr: string;
  config_file_path: string;
  config_source: string;
  presets: PresetName[];
  supports_multimodal?: boolean;
}

export interface ConfigPatch {
  preset?: PresetName;
  openai_base_url?: string;
  openai_model?: string;
  openai_api_key?: string;
  primary_model_vision?: boolean;
  vision_model?: string;
  vision_base_url?: string;
  vision_api_key?: string;
  clear_vision_api_key?: boolean;
  voice_model?: string;
  voice_base_url?: string;
  voice_api_key?: string;
  clear_voice_api_key?: boolean;
  fallback_models?: string[];
  temperature?: number;
  history_turns?: number;
  system_prompt?: string;
}

export interface BuiltinToolView {
  name: string;
  category: string;
  title: string;
  description: string;
  mutating: boolean;
  default_enabled: boolean;
  enabled: boolean;
}

export interface McpToolView {
  name: string;
  wire_name: string;
  description: string;
  mutating: boolean;
  enabled: boolean;
}

export interface McpServerConfigPayload {
  id: string;
  name: string;
  transport: 'stdio' | 'http';
  enabled: boolean;
  command: string;
  args: string[];
  env: Record<string, string>;
  url: string;
  headers: Record<string, string>;
  tool_enabled: Record<string, boolean>;
}

export interface McpServerView extends McpServerConfigPayload {
  status: string;
  error: string | null;
  tools: McpToolView[];
}

export type PermissionPreset = 'request_review' | 'default' | 'auto' | 'turbo';

export const PERMISSION_PRESETS: Array<{
  value: PermissionPreset;
  label: string;
  description: string;
}> = [
  {
    value: 'request_review',
    label: 'Request Review',
    description: 'Every command requires approval.',
  },
  {
    value: 'default',
    label: 'Default',
    description: 'Ask before sensitive operations.',
  },
  {
    value: 'auto',
    label: 'Auto',
    description: 'Automatically decide if commands run.',
  },
  {
    value: 'turbo',
    label: 'Turbo',
    description: 'Run all commands without restrictions.',
  },
];

export const QUESTION_BOX_MULTI_HINT =
  'Set `is_multi_select: true` when multiple options can apply.';

export const QUESTION_BOX_PROMPT_HINT = `When requirements or important choices are unclear, call \`ask_question\` with 2-4 clear options instead of guessing; ${QUESTION_BOX_MULTI_HINT.charAt(0).toLowerCase()}${QUESTION_BOX_MULTI_HINT.slice(1)}`;

export interface ToolsConfigView {
  enabled: boolean;
  workspace_root: string;
  effective_workspace_root: string;
  max_steps: number;
  confirm_mutations: boolean;
  permission_preset: PermissionPreset;
}

export interface ToolsStateResponse {
  config: ToolsConfigView;
  builtins: BuiltinToolView[];
  mcp_servers: McpServerView[];
}

export interface ToolsPatch {
  enabled?: boolean;
  workspace_root?: string;
  max_steps?: number;
  confirm_mutations?: boolean;
  permission_preset?: PermissionPreset;
  builtin_enabled?: Record<string, boolean>;
  mcp_servers?: McpServerConfigPayload[];
}

export interface McpRefreshResult {
  server_id: string;
  status: string;
  error: string | null;
  tools: Array<{
    name: string;
    description: string;
    mutating: boolean;
  }>;
}
