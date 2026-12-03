import { ChevronDown, Eye, EyeOff, RefreshCw, Trash2 } from 'lucide-react';
import { useState } from 'react';
import type { ModelsLookupOptions, ModelsLookupResult } from '../hooks/useConfig';
import type { ModelCapabilities } from '../types/config';

interface EndpointOverrideSectionProps {
  idPrefix: string;
  title: string;
  description: string;
  modelLabel: string;
  modelPlaceholder: string;
  modelValue: string;
  onModelChange: (value: string) => void;
  baseUrlValue: string;
  onBaseUrlChange: (value: string) => void;
  apiKeyValue: string;
  onApiKeyChange: (value: string) => void;
  hasSavedKey: boolean;
  maskedSavedKey: string;
  clearKeyPending: boolean;
  onToggleClearKey: () => void;
  fallbackModels: string[];
  fallbackCapabilities?: Record<string, ModelCapabilities>;
  badgeForModel?: (id: string, caps?: ModelCapabilities) => string | null;
  primaryBaseUrl: string;
  primaryApiKey: string;
  onLookupModels: (opts?: ModelsLookupOptions) => Promise<ModelsLookupResult>;
}

export function EndpointOverrideSection({
  idPrefix,
  title,
  description,
  modelLabel,
  modelPlaceholder,
  modelValue,
  onModelChange,
  baseUrlValue,
  onBaseUrlChange,
  apiKeyValue,
  onApiKeyChange,
  hasSavedKey,
  maskedSavedKey,
  clearKeyPending,
  onToggleClearKey,
  fallbackModels,
  fallbackCapabilities = {},
  badgeForModel,
  primaryBaseUrl,
  primaryApiKey,
  onLookupModels,
}: EndpointOverrideSectionProps) {
  const [showKey, setShowKey] = useState(false);
  const [loadingModels, setLoadingModels] = useState(false);
  const [localModels, setLocalModels] = useState<string[] | null>(null);
  const [localCaps, setLocalCaps] = useState<Record<string, ModelCapabilities>>({});
  const [lookupError, setLookupError] = useState<string | null>(null);

  const safeModel = modelValue ?? '';
  const safeBaseUrl = baseUrlValue ?? '';
  const safeApiKey = apiKeyValue ?? '';
  const safePrimaryUrl = primaryBaseUrl ?? '';
  const safePrimaryKey = primaryApiKey ?? '';

  const hasCustomUrl = safeBaseUrl.trim().length > 0;
  const displayedModels = localModels ?? (hasCustomUrl ? [] : fallbackModels);
  const displayedCaps = localModels ? localCaps : fallbackCapabilities;

  const handleLoadModels = async () => {
    setLoadingModels(true);
    setLookupError(null);
    try {
      const targetUrl = safeBaseUrl.trim() || safePrimaryUrl.trim();
      const targetKey =
        safeApiKey.trim() || (!hasCustomUrl ? safePrimaryKey.trim() : '');
      const result = await onLookupModels({
        baseUrl: targetUrl || undefined,
        apiKey: targetKey || undefined,
      });
      setLocalModels(result.models);
      setLocalCaps(result.capabilities);
      if (result.error) {
        setLookupError(result.error);
      }
    } catch (err) {
      setLocalModels([]);
      setLookupError(
        err instanceof Error ? err.message : 'Failed loading models',
      );
    } finally {
      setLoadingModels(false);
    }
  };

  const modelInputId = `cfg-${idPrefix}-model`;
  const listId = `cfg-${idPrefix}-models-list`;
  const urlInputId = `cfg-${idPrefix}-url`;
  const keyInputId = `cfg-${idPrefix}-key`;
  const descId = `cfg-${idPrefix}-desc`;

  return (
    <section
      className="rounded-xl border p-4 space-y-3"
      style={{
        backgroundColor: 'var(--bg-elevated)',
        borderColor: 'var(--border-subtle)',
      }}
    >
      <div>
        <div className="text-xs font-semibold uppercase tracking-wider" style={{ color: 'var(--text-primary)' }}>
          {title}
        </div>
        <p id={descId} className="text-xs m-0 mt-1" style={{ color: 'var(--text-muted)' }}>
          {description}
        </p>
      </div>

      <div>
        <div className="flex items-center justify-between gap-2 mb-1">
          <label htmlFor={modelInputId} className="text-xs font-medium">
            {modelLabel}
          </label>
          <div className="flex items-center gap-1.5">
            {safeModel.trim() && (
              <button
                type="button"
                onClick={() => onModelChange('')}
                className="text-xs px-2 py-0.5 rounded border cursor-pointer min-h-[26px]"
                style={{
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-muted)',
                }}
              >
                Clear
              </button>
            )}
            <button
              type="button"
              onClick={() => void handleLoadModels()}
              disabled={loadingModels}
              className="inline-flex items-center gap-1 text-xs font-medium cursor-pointer min-h-[26px] px-2 rounded border"
              style={{
                backgroundColor: 'var(--bg-surface)',
                borderColor: 'var(--border-subtle)',
                color: 'var(--text-primary)',
              }}
            >
              <RefreshCw
                className={`w-3 h-3 ${loadingModels ? 'animate-spin' : ''}`}
                aria-hidden="true"
              />
              <span>{loadingModels ? 'Loading…' : 'Load models'}</span>
            </button>
          </div>
        </div>

        <input
          id={modelInputId}
          type="text"
          list={listId}
          value={safeModel}
          onChange={(e) => onModelChange(e.target.value)}
          placeholder={modelPlaceholder}
          aria-describedby={descId}
          autoCorrect="off"
          autoCapitalize="none"
          spellCheck={false}
          className="w-full px-3 py-2 rounded-lg border text-sm"
          style={{
            backgroundColor: 'var(--bg-surface)',
            borderColor: 'var(--border-subtle)',
            color: 'var(--text-primary)',
          }}
        />
        <datalist id={listId}>
          {displayedModels.map((m) => (
            <option key={m} value={m} />
          ))}
        </datalist>

        {lookupError && (
          <p className="text-[11px] mt-1 m-0" style={{ color: 'var(--status-error)' }}>
            Could not list models: {lookupError}
          </p>
        )}

        {displayedModels.length > 0 && (
          <div className="flex flex-wrap gap-1.5 mt-2">
            {displayedModels.slice(0, 12).map((m) => {
              const selected = safeModel.trim() === m;
              const badge = badgeForModel?.(m, displayedCaps[m]);
              return (
                <button
                  key={m}
                  type="button"
                  onClick={() => onModelChange(m)}
                  className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-md text-[11px] border cursor-pointer min-h-[26px]"
                  style={{
                    backgroundColor: selected
                      ? 'var(--accent)'
                      : 'var(--bg-surface)',
                    color: selected
                      ? 'var(--accent-contrast)'
                      : 'var(--text-primary)',
                    borderColor: selected
                      ? 'var(--accent)'
                      : 'var(--border-subtle)',
                  }}
                >
                  <span>{m}</span>
                  {badge && (
                    <span className="opacity-75 text-[10px]">· {badge}</span>
                  )}
                </button>
              );
            })}
          </div>
        )}
      </div>

      <details
        className="thought-details pt-1"
        open={hasCustomUrl || hasSavedKey}
      >
        <summary
          className="inline-flex items-center gap-1.5 text-xs font-medium select-none min-h-[26px]"
          style={{ color: 'var(--text-muted)' }}
        >
          <span>Custom Endpoint &amp; API Key (Optional)</span>
          <ChevronDown
            className="thought-chevron w-3.5 h-3.5"
            aria-hidden="true"
          />
        </summary>

        <div className="pt-2.5 space-y-3">
          <div>
            <label htmlFor={urlInputId} className="block text-xs font-medium mb-1">
              Override Base URL
            </label>
            <input
              id={urlInputId}
              type="url"
              value={safeBaseUrl}
              onChange={(e) => {
                onBaseUrlChange(e.target.value);
                setLocalModels(null);
                setLookupError(null);
              }}
              placeholder="Leave blank to share main Base URL"
              autoCorrect="off"
              autoCapitalize="none"
              spellCheck={false}
              className="w-full px-3 py-2 rounded-lg border text-sm"
              style={{
                backgroundColor: 'var(--bg-surface)',
                borderColor: 'var(--border-subtle)',
                color: 'var(--text-primary)',
              }}
            />
          </div>

          <div>
            <div className="flex items-center justify-between gap-2 mb-1">
              <label htmlFor={keyInputId} className="text-xs font-medium">
                Override API Key
              </label>
              {hasSavedKey && (
                <button
                  type="button"
                  onClick={onToggleClearKey}
                  aria-pressed={clearKeyPending}
                  className="inline-flex items-center gap-1 text-[11px] px-2 py-0.5 rounded border cursor-pointer"
                  style={{
                    borderColor: clearKeyPending
                      ? 'var(--status-error)'
                      : 'var(--border-subtle)',
                    color: clearKeyPending
                      ? 'var(--status-error)'
                      : 'var(--text-muted)',
                  }}
                >
                  <Trash2 className="w-3 h-3" aria-hidden="true" />
                  <span>{clearKeyPending ? 'Will clear key' : 'Clear saved key'}</span>
                </button>
              )}
            </div>
            <p className="text-[11px] mt-0 mb-1.5" style={{ color: 'var(--text-muted)' }}>
              {hasSavedKey
                ? `Current: ${maskedSavedKey} — leave blank to keep`
                : 'Leave blank to share main API key when using the same Base URL'}
            </p>
            <div className="flex gap-2">
              <input
                id={keyInputId}
                type={showKey ? 'text' : 'password'}
                autoComplete="off"
                value={safeApiKey}
                onChange={(e) => onApiKeyChange(e.target.value)}
                placeholder="Optional custom API key"
                className="flex-1 px-3 py-2 rounded-lg border text-sm"
                style={{
                  backgroundColor: 'var(--bg-surface)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-primary)',
                }}
              />
              <button
                type="button"
                onClick={() => setShowKey((v) => !v)}
                aria-pressed={showKey}
                aria-label={showKey ? 'Hide override API key' : 'Show override API key'}
                className="inline-flex items-center justify-center px-3 rounded-lg border cursor-pointer min-w-[40px] min-h-[38px]"
                style={{
                  backgroundColor: 'var(--bg-surface)',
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
        </div>
      </details>
    </section>
  );
}
