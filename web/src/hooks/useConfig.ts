import { useCallback, useEffect, useState } from 'react';
import type { BotConfig, ConfigPatch, ModelCapabilities } from '../types/config';

export interface ModelsLookupOptions {
  baseUrl?: string;
  apiKey?: string;
}

export interface ModelsLookupResult {
  models: string[];
  capabilities: Record<string, ModelCapabilities>;
  error: string | null;
}

async function readJsonSafe(res: Response): Promise<Record<string, unknown> | null> {
  const text = await res.text();
  if (!text.trim()) return null;
  try {
    return JSON.parse(text) as Record<string, unknown>;
  } catch {
    return null;
  }
}

function normalizeBotConfig(raw: Record<string, unknown>): BotConfig {
  const str = (key: string, fallback = '') =>
    typeof raw[key] === 'string' ? raw[key] : fallback;
  const bool = (key: string, fallback = false) =>
    typeof raw[key] === 'boolean' ? raw[key] : fallback;
  return {
    openai_base_url: str('openai_base_url'),
    openai_model: str('openai_model'),
    masked_api_key: str('masked_api_key', '(unset)'),
    has_api_key: bool('has_api_key'),
    primary_model_vision: bool('primary_model_vision'),
    vision_model: str('vision_model'),
    vision_base_url: str('vision_base_url'),
    masked_vision_api_key: str('masked_vision_api_key', '(unset)'),
    has_vision_api_key: bool('has_vision_api_key'),
    voice_model: str('voice_model'),
    voice_base_url: str('voice_base_url'),
    masked_voice_api_key: str('masked_voice_api_key', '(unset)'),
    has_voice_api_key: bool('has_voice_api_key'),
    fallback_models: Array.isArray(raw.fallback_models)
      ? raw.fallback_models.filter((v): v is string => typeof v === 'string')
      : [],
    temperature: typeof raw.temperature === 'number' ? raw.temperature : 0.2,
    history_turns: typeof raw.history_turns === 'number' ? raw.history_turns : 12,
    system_prompt: str('system_prompt'),
    bind_addr: str('bind_addr'),
    config_file_path: str('config_file_path'),
    config_source: str('config_source'),
    presets: Array.isArray(raw.presets)
      ? (raw.presets as BotConfig['presets'])
      : ['ollama', 'groq', 'openrouter', 'openai'],
    supports_multimodal: 'vision_model' in raw && 'voice_model' in raw,
  };
}

export function useConfig() {
  const [config, setConfig] = useState<BotConfig | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [availableModels, setAvailableModels] = useState<string[]>([]);
  const [modelCapabilities, setModelCapabilities] = useState<
    Record<string, ModelCapabilities>
  >({});
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [fetchingModels, setFetchingModels] = useState(false);

  const refreshConfig = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await fetch('/api/config');
      const data = await readJsonSafe(res);
      if (!res.ok || !data) {
        throw new Error(
          (data?.error as string) || `HTTP ${res.status} ${res.statusText}`.trim(),
        );
      }
      setConfig(normalizeBotConfig(data));
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed loading config');
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshConfig();
  }, [refreshConfig]);

  const saveConfig = useCallback(async (patch: ConfigPatch): Promise<BotConfig> => {
    const res = await fetch('/api/config', {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(patch),
    });
    const data = await readJsonSafe(res);
    if (!res.ok || !data) {
      throw new Error(
        (data?.error as string) || `HTTP ${res.status} ${res.statusText}`.trim(),
      );
    }
    const updated = normalizeBotConfig(data);
    setConfig(updated);
    return updated;
  }, []);

  const clearModels = useCallback(() => {
    setAvailableModels([]);
    setModelCapabilities({});
    setModelsError(null);
  }, []);

  const lookupModels = useCallback(
    async (opts?: ModelsLookupOptions): Promise<ModelsLookupResult> => {
      const hasOverride =
        Boolean(opts?.baseUrl?.trim()) || Boolean(opts?.apiKey?.trim());
      let res = await fetch(
        '/api/models',
        hasOverride
          ? {
              method: 'POST',
              headers: { 'Content-Type': 'application/json' },
              body: JSON.stringify({
                openai_base_url: opts?.baseUrl?.trim() || undefined,
                openai_api_key: opts?.apiKey?.trim() || undefined,
              }),
            }
          : { method: 'GET' },
      );

      // Older lightbot binaries only expose GET /api/models and return 405 on POST.
      if (hasOverride && res.status === 405) {
        res = await fetch('/api/models', { method: 'GET' });
      }

      const data = await readJsonSafe(res);
      if (!res.ok) {
        throw new Error(
          (data?.error as string) || `HTTP ${res.status} ${res.statusText}`.trim(),
        );
      }
      const models = Array.isArray(data?.models) ? (data.models as string[]) : [];
      const capabilities =
        data?.capabilities && typeof data.capabilities === 'object'
          ? (data.capabilities as Record<string, ModelCapabilities>)
          : {};
      const errMsg = data?.error ? String(data.error) : null;
      return { models, capabilities, error: errMsg };
    },
    [],
  );

  const fetchModels = useCallback(
    async (opts?: ModelsLookupOptions) => {
      setFetchingModels(true);
      setModelsError(null);
      try {
        const result = await lookupModels(opts);
        if (result.error) {
          setModelsError(result.error);
        }
        setAvailableModels(result.models);
        setModelCapabilities(result.capabilities);
      } catch (err) {
        setAvailableModels([]);
        setModelCapabilities({});
        setModelsError(err instanceof Error ? err.message : 'Failed listing models');
      } finally {
        setFetchingModels(false);
      }
    },
    [lookupModels],
  );

  return {
    config,
    loading,
    error,
    availableModels,
    modelCapabilities,
    modelsError,
    fetchingModels,
    refreshConfig,
    saveConfig,
    fetchModels,
    lookupModels,
    clearModels,
  };
}
