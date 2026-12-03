import {
  Check,
  ChevronDown,
  ShieldAlert,
  SkipForward,
  Wrench,
  XCircle,
} from 'lucide-react';
import { memo } from 'react';

interface ToolCallPartLike {
  type: string;
  toolCallId: string;
  toolName?: string;
  title?: string;
  state: string;
  input?: unknown;
  output?: unknown;
  errorText?: string;
  approval?: {
    id: string;
    approved?: boolean;
    requestReason?: string;
    reason?: string;
  };
}

interface ToolCallBlockProps {
  part: ToolCallPartLike;
  defaultOpen?: boolean;
  onApproveTool?: (approvalId: string, approved: boolean) => void;
}

function summarizeInput(input: unknown): string {
  if (!input || typeof input !== 'object') return '';
  const obj = input as Record<string, unknown>;
  for (const key of ['path', 'command', 'query', 'url', 'pattern']) {
    if (typeof obj[key] === 'string' && obj[key]) {
      const val = String(obj[key]);
      return val.length > 56 ? `${val.slice(0, 56)}…` : val;
    }
  }
  return '';
}

function formatJsonOrText(val: unknown): string {
  if (val === undefined) return '';
  if (typeof val === 'string') return val;
  try {
    return JSON.stringify(val, null, 2);
  } catch {
    return String(val);
  }
}

function extractDiffCounts(output: unknown): { added: number; deleted: number } | null {
  if (!output || typeof output !== 'object') return null;
  const obj = output as Record<string, unknown>;
  if (typeof obj.added === 'number' && typeof obj.deleted === 'number') {
    return { added: obj.added, deleted: obj.deleted };
  }
  return null;
}

export const ToolCallBlock = memo(function ToolCallBlock({
  part,
  defaultOpen = false,
  onApproveTool,
}: ToolCallBlockProps) {
  const displayName =
    part.title ||
    part.toolName ||
    part.type.replace(/^tool-/, '') ||
    'tool';
  const summaryArg = summarizeInput(part.input);
  const diffCounts = extractDiffCounts(part.output);

  const isRunning =
    part.state === 'input-streaming' ||
    part.state === 'input-available' ||
    part.state === 'approval-responded';
  const needsApproval = part.state === 'approval-requested';
  const isError = part.state === 'output-error';
  const isDenied = part.state === 'output-denied';
  const isDone = part.state === 'output-available';
  const isSkipped =
    isDone &&
    Boolean(
      part.output &&
        typeof part.output === 'object' &&
        (part.output as Record<string, unknown>).skipped === true,
    );

  const statusColor = needsApproval || isRunning
    ? 'var(--status-calling)'
    : isError || isDenied
      ? 'var(--status-error)'
      : isSkipped
        ? 'var(--text-muted)'
        : 'var(--status-success)';

  const statusText = needsApproval
    ? `Approve ${displayName}?`
    : isRunning
      ? `Running ${displayName}…`
      : isDenied
        ? `Denied ${displayName}`
        : isError
          ? `Failed ${displayName}`
          : isSkipped
            ? `Skipped ${displayName}`
            : `Ran ${displayName}`;

  return (
    <div className="mb-2.5">
      <details
        className="thought-details bg-transparent border-0"
        open={defaultOpen || needsApproval}
      >
        <summary
          className="inline-flex items-center gap-1.5 py-1 text-xs font-medium select-none min-h-[28px] cursor-pointer"
          style={{ color: 'var(--text-muted)' }}
        >
          <ChevronDown
            className="thought-chevron w-3.5 h-3.5 shrink-0 opacity-75"
            aria-hidden="true"
          />
          {needsApproval ? (
            <ShieldAlert
              className="w-3.5 h-3.5 shrink-0"
              style={{ color: statusColor }}
              aria-hidden="true"
            />
          ) : isError || isDenied ? (
            <XCircle
              className="w-3.5 h-3.5 shrink-0"
              style={{ color: statusColor }}
              aria-hidden="true"
            />
          ) : isSkipped ? (
            <SkipForward
              className="w-3.5 h-3.5 shrink-0"
              style={{ color: statusColor }}
              aria-hidden="true"
            />
          ) : isDone ? (
            <Check
              className="w-3.5 h-3.5 shrink-0"
              style={{ color: statusColor }}
              aria-hidden="true"
            />
          ) : (
            <Wrench
              className={`w-3.5 h-3.5 shrink-0 ${isRunning ? 'animate-pulse' : ''}`}
              style={{ color: statusColor }}
              aria-hidden="true"
            />
          )}
          <span style={{ color: 'var(--text-primary)' }}>{statusText}</span>
          {summaryArg && (
            <span className="font-mono text-[11px] opacity-70 truncate max-w-[300px]">
              · {summaryArg}
            </span>
          )}
          {diffCounts && (
            <span className="inline-flex items-center gap-1.5 font-mono text-[11px] tabular-nums ml-1">
              <span className="font-semibold" style={{ color: 'var(--diff-add-fg)' }}>
                +{diffCounts.added}
              </span>
              <span className="font-semibold" style={{ color: 'var(--diff-del-fg)' }}>
                -{diffCounts.deleted}
              </span>
            </span>
          )}
        </summary>

        <div
          className="ml-5 mt-1 p-2.5 rounded-lg border text-xs space-y-2"
          style={{
            backgroundColor: 'var(--bg-elevated)',
            borderColor: needsApproval ? 'var(--status-calling)' : 'var(--border-subtle)',
          }}
        >
          {part.input !== undefined && (
            <div>
              <div className="text-[11px] font-medium mb-1" style={{ color: 'var(--text-muted)' }}>
                Arguments
              </div>
              <pre
                className="m-0 p-2 rounded border text-[11px] font-mono overflow-x-auto max-h-40"
                style={{
                  backgroundColor: 'var(--bg-surface)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-primary)',
                }}
              >
                {formatJsonOrText(part.input)}
              </pre>
            </div>
          )}

          {needsApproval && part.approval && onApproveTool && (
            <div className="flex items-center justify-between gap-3 pt-1">
              <span className="text-xs" style={{ color: 'var(--text-muted)' }}>
                {part.approval.requestReason || 'Confirm this mutating tool action.'}
              </span>
              <div className="flex items-center gap-2 shrink-0">
                <button
                  type="button"
                  onClick={() => onApproveTool(part.approval!.id, false)}
                  className="px-2.5 py-1 rounded-md border text-xs font-medium cursor-pointer min-h-[28px]"
                  style={{
                    backgroundColor: 'var(--bg-surface)',
                    borderColor: 'var(--border-strong)',
                    color: 'var(--text-primary)',
                  }}
                >
                  Deny
                </button>
                <button
                  type="button"
                  onClick={() => onApproveTool(part.approval!.id, true)}
                  className="px-3 py-1 rounded-md text-xs font-semibold cursor-pointer min-h-[28px]"
                  style={{
                    backgroundColor: 'var(--accent)',
                    color: 'var(--accent-contrast)',
                  }}
                >
                  Approve
                </button>
              </div>
            </div>
          )}

          {part.output !== undefined && (
            <div>
              <div className="text-[11px] font-medium mb-1" style={{ color: 'var(--text-muted)' }}>
                Result
              </div>
              <pre
                className="m-0 p-2 rounded border text-[11px] font-mono overflow-auto max-h-56 whitespace-pre-wrap"
                style={{
                  backgroundColor: 'var(--bg-surface)',
                  borderColor: 'var(--border-subtle)',
                  color: 'var(--text-primary)',
                }}
              >
                {formatJsonOrText(part.output)}
              </pre>
            </div>
          )}

          {part.errorText && (
            <div role="alert" className="text-xs" style={{ color: 'var(--status-error)' }}>
              {part.errorText}
            </div>
          )}
        </div>
      </details>
    </div>
  );
});
