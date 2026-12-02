import { useCallback, useEffect, useState } from 'react';
import type {
  ContrastPreference,
  ConversationStepsPreference,
  ConversationWidthPreference,
  DarkThemePreset,
  FontFamilyPreference,
  FontSizePreference,
  LightThemePreset,
  ThemeColors,
  UiPreferences,
} from '../types/config';

const STORAGE_KEY = 'lightbot-ui-prefs-v2';

export interface SyntaxPalette {
  comment: string;
  keyword: string;
  fn: string;
  type: string;
  string: string;
  number: string;
  params: string;
}

export interface AppThemePresetDef extends ThemeColors {
  label: string;
  syntax: SyntaxPalette;
}

const DRACULA_SYNTAX: SyntaxPalette = {
  comment: '#6272A4',
  keyword: '#FF79C6',
  fn: '#50FA7B',
  type: '#8BE9FD',
  string: '#F1FA8C',
  number: '#BD93F9',
  params: '#FFB86C',
};

const EVERFOREST_SYNTAX: SyntaxPalette = {
  comment: '#859289',
  keyword: '#E67E80',
  fn: '#A7C080',
  type: '#83C092',
  string: '#DBBC7F',
  number: '#D699B6',
  params: '#E69875',
};

const GITHUB_DARK_SYNTAX: SyntaxPalette = {
  comment: '#8B949E',
  keyword: '#FF7B72',
  fn: '#D2A8FF',
  type: '#79C0FF',
  string: '#A5D6FF',
  number: '#79C0FF',
  params: '#FFA657',
};

const ONE_DARK_SYNTAX: SyntaxPalette = {
  comment: '#5C6370',
  keyword: '#C678DD',
  fn: '#61AFEF',
  type: '#E5C07B',
  string: '#98C379',
  number: '#D19A66',
  params: '#E06C75',
};

export const DARK_THEME_PRESETS: Record<
  Exclude<DarkThemePreset, 'custom'>,
  AppThemePresetDef
> = {
  monochrome: {
    label: 'Monochrome',
    background: '#0B0B0C',
    foreground: '#F4F4F6',
    accent: '#FFFFFF',
    syntax: DRACULA_SYNTAX,
  },
  'default-dark': {
    label: 'Default Dark',
    background: '#070708',
    foreground: '#FFFFFF',
    accent: '#2F71E3',
    syntax: DRACULA_SYNTAX,
  },
  dracula: {
    label: 'Dracula',
    background: '#282A36',
    foreground: '#F8F8F2',
    accent: '#BD93F9',
    syntax: DRACULA_SYNTAX,
  },
  everforest: {
    label: 'Everforest',
    background: '#2D353B',
    foreground: '#D3C6AA',
    accent: '#A7C080',
    syntax: EVERFOREST_SYNTAX,
  },
  'github-dark': {
    label: 'GitHub Dark',
    background: '#0D1117',
    foreground: '#E6EDF3',
    accent: '#79C0FF',
    syntax: GITHUB_DARK_SYNTAX,
  },
  'one-dark': {
    label: 'One Dark',
    background: '#282C34',
    foreground: '#ABB2BF',
    accent: '#C678DD',
    syntax: ONE_DARK_SYNTAX,
  },
};

export const LIGHT_THEME_PRESETS: Record<
  Exclude<LightThemePreset, 'custom'>,
  AppThemePresetDef
> = {
  'default-light': {
    label: 'Default Light',
    background: '#FAFAFA',
    foreground: '#0F0F12',
    accent: '#111114',
    syntax: DRACULA_SYNTAX,
  },
  'everforest-light': {
    label: 'Everforest Light',
    background: '#FDF6E3',
    foreground: '#5C6A72',
    accent: '#8DA101',
    syntax: EVERFOREST_SYNTAX,
  },
  'github-light': {
    label: 'GitHub Light',
    background: '#FFFFFF',
    foreground: '#1F2328',
    accent: '#0969DA',
    syntax: GITHUB_DARK_SYNTAX,
  },
};

const FONT_STACKS: Record<FontFamilyPreference, string> = {
  inter: 'Inter, -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
  system: '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif',
  mono: 'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
};

export const CONVERSATION_WIDTH_CLASS: Record<
  ConversationWidthPreference,
  string
> = {
  narrow: 'max-w-xl',
  default: 'max-w-3xl',
  wide: 'max-w-5xl',
  fill: 'max-w-none',
};

const DEFAULT_PREFS: UiPreferences = {
  theme: 'dark',
  contrast: 'default',
  fontFamily: 'inter',
  fontSize: 14,
  conversationSteps: 'default',
  conversationWidth: 'default',
  darkThemePreset: 'monochrome',
  darkThemeColors: {
    background: DARK_THEME_PRESETS.monochrome.background,
    foreground: DARK_THEME_PRESETS.monochrome.foreground,
    accent: DARK_THEME_PRESETS.monochrome.accent,
  },
  lightThemePreset: 'default-light',
  lightThemeColors: {
    background: LIGHT_THEME_PRESETS['default-light'].background,
    foreground: LIGHT_THEME_PRESETS['default-light'].foreground,
    accent: LIGHT_THEME_PRESETS['default-light'].accent,
  },
  sendShortcut: 'enter',
  defaultThoughtsOpen: true,
  autoScroll: true,
  density: 'comfortable',
  sidebarOpen: true,
};

function isValidHex(v: unknown): v is string {
  return typeof v === 'string' && /^#[0-9a-fA-F]{6}$/.test(v);
}

function parseHex(hex: string): [number, number, number] {
  const clean = hex.replace('#', '');
  const r = Number.parseInt(clean.slice(0, 2), 16);
  const g = Number.parseInt(clean.slice(2, 4), 16);
  const b = Number.parseInt(clean.slice(4, 6), 16);
  return [
    Number.isFinite(r) ? r : 0,
    Number.isFinite(g) ? g : 0,
    Number.isFinite(b) ? b : 0,
  ];
}

function toHex(r: number, g: number, b: number): string {
  const clamp = (n: number) => Math.max(0, Math.min(255, Math.round(n)));
  return (
    '#' +
    [clamp(r), clamp(g), clamp(b)]
      .map((v) => v.toString(16).padStart(2, '0'))
      .join('')
      .toUpperCase()
  );
}

function mixHex(a: string, b: string, t: number): string {
  const [r1, g1, b1] = parseHex(a);
  const [r2, g2, b2] = parseHex(b);
  return toHex(r1 + (r2 - r1) * t, g1 + (g2 - g1) * t, b1 + (b2 - b1) * t);
}

function relativeLuminance(hex: string): number {
  const [r, g, b] = parseHex(hex).map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function loadInitialPrefs(): UiPreferences {
  try {
    const raw =
      window.localStorage.getItem(STORAGE_KEY) ||
      window.localStorage.getItem('lightbot-ui-prefs-v1');
    if (!raw) return DEFAULT_PREFS;
    const parsed = JSON.parse(raw) as Partial<UiPreferences>;

    const darkPreset: DarkThemePreset =
      parsed.darkThemePreset &&
      (parsed.darkThemePreset in DARK_THEME_PRESETS ||
        parsed.darkThemePreset === 'custom')
        ? parsed.darkThemePreset
        : DEFAULT_PREFS.darkThemePreset;

    const darkBase =
      darkPreset === 'custom'
        ? DARK_THEME_PRESETS.monochrome
        : DARK_THEME_PRESETS[darkPreset];

    const darkColors: ThemeColors = {
      background: isValidHex(parsed.darkThemeColors?.background)
        ? parsed.darkThemeColors.background.toUpperCase()
        : darkBase.background,
      foreground: isValidHex(parsed.darkThemeColors?.foreground)
        ? parsed.darkThemeColors.foreground.toUpperCase()
        : darkBase.foreground,
      accent: isValidHex(parsed.darkThemeColors?.accent)
        ? parsed.darkThemeColors.accent.toUpperCase()
        : darkBase.accent,
    };

    const lightPreset: LightThemePreset =
      parsed.lightThemePreset &&
      (parsed.lightThemePreset in LIGHT_THEME_PRESETS ||
        parsed.lightThemePreset === 'custom')
        ? parsed.lightThemePreset
        : DEFAULT_PREFS.lightThemePreset;

    const lightBase =
      lightPreset === 'custom'
        ? LIGHT_THEME_PRESETS['default-light']
        : LIGHT_THEME_PRESETS[lightPreset];

    const lightColors: ThemeColors = {
      background: isValidHex(parsed.lightThemeColors?.background)
        ? parsed.lightThemeColors.background.toUpperCase()
        : lightBase.background,
      foreground: isValidHex(parsed.lightThemeColors?.foreground)
        ? parsed.lightThemeColors.foreground.toUpperCase()
        : lightBase.foreground,
      accent: isValidHex(parsed.lightThemeColors?.accent)
        ? parsed.lightThemeColors.accent.toUpperCase()
        : lightBase.accent,
    };

    const contrast: ContrastPreference =
      parsed.contrast === 'strong' ? 'strong' : 'default';

    const fontFamily: FontFamilyPreference =
      parsed.fontFamily === 'system' || parsed.fontFamily === 'mono'
        ? parsed.fontFamily
        : 'inter';

    const fontSize: FontSizePreference =
      parsed.fontSize === 12 ||
      parsed.fontSize === 13 ||
      parsed.fontSize === 14 ||
      parsed.fontSize === 15 ||
      parsed.fontSize === 16
        ? parsed.fontSize
        : 14;

    const conversationSteps: ConversationStepsPreference =
      parsed.conversationSteps === 'verbose' ? 'verbose' : 'default';

    const conversationWidth: ConversationWidthPreference =
      parsed.conversationWidth === 'narrow' ||
      parsed.conversationWidth === 'wide' ||
      parsed.conversationWidth === 'fill'
        ? parsed.conversationWidth
        : 'default';

    return {
      theme:
        parsed.theme === 'dark' || parsed.theme === 'light' || parsed.theme === 'system'
          ? parsed.theme
          : DEFAULT_PREFS.theme,
      contrast,
      fontFamily,
      fontSize,
      conversationSteps,
      conversationWidth,
      darkThemePreset: darkPreset,
      darkThemeColors: darkColors,
      lightThemePreset: lightPreset,
      lightThemeColors: lightColors,
      sendShortcut:
        parsed.sendShortcut === 'cmd-enter' ? 'cmd-enter' : 'enter',
      defaultThoughtsOpen:
        typeof parsed.defaultThoughtsOpen === 'boolean'
          ? parsed.defaultThoughtsOpen
          : DEFAULT_PREFS.defaultThoughtsOpen,
      autoScroll:
        typeof parsed.autoScroll === 'boolean'
          ? parsed.autoScroll
          : DEFAULT_PREFS.autoScroll,
      density: parsed.density === 'compact' ? 'compact' : 'comfortable',
      sidebarOpen:
        typeof parsed.sidebarOpen === 'boolean'
          ? parsed.sidebarOpen
          : DEFAULT_PREFS.sidebarOpen,
    };
  } catch {
    return DEFAULT_PREFS;
  }
}

export function usePreferences() {
  const [prefs, setPrefs] = useState<UiPreferences>(loadInitialPrefs);
  const [systemDark, setSystemDark] = useState<boolean>(() =>
    window.matchMedia('(prefers-color-scheme: dark)').matches,
  );

  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const effectiveIsDark =
    prefs.theme === 'dark' || (prefs.theme === 'system' && systemDark);

  useEffect(() => {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
    } catch {
      // Ignore storage quota issues
    }

    const root = document.documentElement;
    if (prefs.theme === 'system') {
      root.removeAttribute('data-theme');
    } else {
      root.setAttribute('data-theme', prefs.theme);
    }
    root.setAttribute('data-contrast', prefs.contrast);
    root.style.setProperty('--font-ui', FONT_STACKS[prefs.fontFamily]);
    root.style.setProperty('--font-size-base', `${prefs.fontSize}px`);

    const activeColors = effectiveIsDark
      ? prefs.darkThemeColors
      : prefs.lightThemeColors;
    const bg = activeColors.background;
    const fg = activeColors.foreground;
    const accent = activeColors.accent;
    const strong = prefs.contrast === 'strong';

    const bgSidebar = effectiveIsDark
      ? mixHex(bg, '#FFFFFF', 0.03)
      : mixHex(bg, '#000000', 0.03);
    const bgSurface = effectiveIsDark
      ? mixHex(bg, fg, 0.05)
      : mixHex(bg, '#FFFFFF', 0.6);
    const bgElevated = effectiveIsDark
      ? mixHex(bg, fg, 0.09)
      : mixHex(bg, '#000000', 0.045);
    const bgHover = effectiveIsDark
      ? mixHex(bg, fg, 0.14)
      : mixHex(bg, '#000000', 0.08);
    const bgUser = effectiveIsDark
      ? mixHex(bg, fg, 0.12)
      : mixHex(bg, accent, 0.08);
    const borderSubtle = mixHex(bg, fg, strong ? 0.28 : 0.13);
    const borderStrong = mixHex(bg, fg, strong ? 0.48 : 0.24);
    const textMuted = mixHex(fg, bg, strong ? 0.24 : 0.4);
    const accentContrast =
      relativeLuminance(accent) > 0.4 ? '#09090B' : '#FFFFFF';

    root.style.setProperty('--bg-page', bg);
    root.style.setProperty('--bg-sidebar', bgSidebar);
    root.style.setProperty('--bg-surface', bgSurface);
    root.style.setProperty('--bg-elevated', bgElevated);
    root.style.setProperty('--bg-hover', bgHover);
    root.style.setProperty('--bg-user', bgUser);
    root.style.setProperty('--border-subtle', borderSubtle);
    root.style.setProperty('--border-strong', borderStrong);
    root.style.setProperty('--text-primary', fg);
    root.style.setProperty('--text-muted', textMuted);
    root.style.setProperty('--accent', accent);
    root.style.setProperty('--accent-contrast', accentContrast);

    const syntax = effectiveIsDark
      ? prefs.darkThemePreset === 'custom'
        ? DRACULA_SYNTAX
        : DARK_THEME_PRESETS[prefs.darkThemePreset].syntax
      : prefs.lightThemePreset === 'custom'
        ? DRACULA_SYNTAX
        : LIGHT_THEME_PRESETS[prefs.lightThemePreset].syntax;

    // CodeViewer uses Dracula surface when in Monochrome/Default themes, or follows custom/theme presets cleanly
    const codeUsesPresetBg =
      effectiveIsDark &&
      prefs.darkThemePreset !== 'monochrome' &&
      prefs.darkThemePreset !== 'default-dark';

    const codeBg = codeUsesPresetBg ? bg : '#282A36';
    const codeFg = codeUsesPresetBg ? fg : '#F8F8F2';
    const codeHeaderBg = codeUsesPresetBg
      ? mixHex(bg, '#000000', 0.18)
      : '#21222C';
    const codeBorder = codeUsesPresetBg
      ? mixHex(bg, fg, 0.2)
      : '#44475A';

    root.style.setProperty('--code-bg', codeBg);
    root.style.setProperty('--code-fg', codeFg);
    root.style.setProperty('--code-header-bg', codeHeaderBg);
    root.style.setProperty('--code-border', codeBorder);
    root.style.setProperty('--hl-comment', syntax.comment);
    root.style.setProperty('--hl-keyword', syntax.keyword);
    root.style.setProperty('--hl-fn', syntax.fn);
    root.style.setProperty('--hl-type', syntax.type);
    root.style.setProperty('--hl-string', syntax.string);
    root.style.setProperty('--hl-number', syntax.number);
    root.style.setProperty('--hl-params', syntax.params);
  }, [prefs, effectiveIsDark]);

  const updatePref = useCallback(
    <K extends keyof UiPreferences>(key: K, value: UiPreferences[K]) => {
      setPrefs((prev) => ({ ...prev, [key]: value }));
    },
    [],
  );

  const selectDarkPreset = useCallback(
    (preset: Exclude<DarkThemePreset, 'custom'>) => {
      const p = DARK_THEME_PRESETS[preset];
      setPrefs((prev) => ({
        ...prev,
        darkThemePreset: preset,
        darkThemeColors: {
          background: p.background,
          foreground: p.foreground,
          accent: p.accent,
        },
      }));
    },
    [],
  );

  const selectLightPreset = useCallback(
    (preset: Exclude<LightThemePreset, 'custom'>) => {
      const p = LIGHT_THEME_PRESETS[preset];
      setPrefs((prev) => ({
        ...prev,
        lightThemePreset: preset,
        lightThemeColors: {
          background: p.background,
          foreground: p.foreground,
          accent: p.accent,
        },
      }));
    },
    [],
  );

  const updateThemeColor = useCallback(
    (mode: 'dark' | 'light', key: keyof ThemeColors, hex: string) => {
      const normalized = hex.toUpperCase();
      setPrefs((prev) =>
        mode === 'dark'
          ? {
              ...prev,
              darkThemePreset: 'custom',
              darkThemeColors: { ...prev.darkThemeColors, [key]: normalized },
            }
          : {
              ...prev,
              lightThemePreset: 'custom',
              lightThemeColors: { ...prev.lightThemeColors, [key]: normalized },
            },
      );
    },
    [],
  );

  const resetPrefs = useCallback(() => {
    setPrefs(DEFAULT_PREFS);
  }, []);

  return {
    prefs,
    effectiveIsDark,
    updatePref,
    selectDarkPreset,
    selectLightPreset,
    updateThemeColor,
    resetPrefs,
  };
}
