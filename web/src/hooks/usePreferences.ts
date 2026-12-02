import { useCallback, useEffect, useState } from 'react';
import type { UiPreferences } from '../types/config';

const STORAGE_KEY = 'lightbot-ui-prefs-v1';

const DEFAULT_PREFS: UiPreferences = {
  theme: 'dark',
  sendShortcut: 'enter',
  defaultThoughtsOpen: true,
  autoScroll: true,
  density: 'comfortable',
  sidebarOpen: true,
};

function loadInitialPrefs(): UiPreferences {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_PREFS;
    const parsed = JSON.parse(raw) as Partial<UiPreferences>;
    return {
      theme:
        parsed.theme === 'dark' || parsed.theme === 'light' || parsed.theme === 'system'
          ? parsed.theme
          : DEFAULT_PREFS.theme,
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

  useEffect(() => {
    try {
      window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
    } catch {
      // Ignore storage quota issues
    }
    if (prefs.theme === 'system') {
      document.documentElement.removeAttribute('data-theme');
    } else {
      document.documentElement.setAttribute('data-theme', prefs.theme);
    }
  }, [prefs]);

  const updatePref = useCallback(
    <K extends keyof UiPreferences>(key: K, value: UiPreferences[K]) => {
      setPrefs((prev) => ({ ...prev, [key]: value }));
    },
    [],
  );

  const resetPrefs = useCallback(() => {
    setPrefs(DEFAULT_PREFS);
  }, []);

  return { prefs, updatePref, resetPrefs };
}
