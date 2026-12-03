import { FileCode2, FileDiff, FilePlus2, FileText } from 'lucide-react';
import { memo } from 'react';
import type { TurnFileChanges } from '../types/changes';
import { formatPathDirectory } from '../utils/highlight';

interface FileChangesCardProps {
  changes: TurnFileChanges;
  activeReviewOpen?: boolean;
  onOpenReview: (selectedPath?: string) => void;
}

function FileIcon({ path, action }: { path: string; action: string }) {
  if (action === 'created') {
    return <FilePlus2 className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--status-success)' }} aria-hidden="true" />;
  }
  const ext = path.split('.').pop()?.toLowerCase() || '';
  if (['ts', 'tsx', 'js', 'jsx', 'rs', 'py', 'go', 'css', 'html', 'json'].includes(ext)) {
    return <FileCode2 className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--hl-type)' }} aria-hidden="true" />;
  }
  return <FileText className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--text-muted)' }} aria-hidden="true" />;
}

/**
 * Antigravity-style summary card inside an assistant turn listing all changed files
 * with `+added` / `-deleted` counts and a `Review` button to open the side diff pane.
 */
export const FileChangesCard = memo(function FileChangesCard({
  changes,
  activeReviewOpen = false,
  onOpenReview,
}: FileChangesCardProps) {
  if (!changes.files || changes.files.length === 0) {
    return null;
  }

  const fileCount = changes.files.length;

  return (
    <section
      aria-label={`${fileCount} ${fileCount === 1 ? 'file' : 'files'} changed`}
      className="mt-3 rounded-xl border overflow-hidden"
      style={{
        backgroundColor: 'var(--bg-surface)',
        borderColor: activeReviewOpen ? 'var(--border-strong)' : 'var(--border-subtle)',
      }}
    >
      <div
        className="flex items-center justify-between gap-3 px-3.5 py-2 border-b"
        style={{
          backgroundColor: 'var(--bg-elevated)',
          borderColor: 'var(--border-subtle)',
        }}
      >
        <div className="flex items-center gap-2 min-w-0 text-xs font-medium">
          <span style={{ color: 'var(--text-primary)' }}>
            {fileCount} {fileCount === 1 ? 'file' : 'files'} changed
          </span>
          <span
            className="font-mono tabular-nums font-semibold"
            style={{ color: 'var(--diff-add-fg)' }}
            aria-label={`${changes.total_added} lines added`}
          >
            +{changes.total_added}
          </span>
          <span
            className="font-mono tabular-nums font-semibold"
            style={{ color: 'var(--diff-del-fg)' }}
            aria-label={`${changes.total_deleted} lines deleted`}
          >
            -{changes.total_deleted}
          </span>
        </div>

        <button
          type="button"
          onClick={() => onOpenReview()}
          className="inline-flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-xs font-medium border cursor-pointer transition-colors min-h-[28px] shrink-0"
          style={{
            backgroundColor: activeReviewOpen ? 'var(--accent)' : 'var(--bg-surface)',
            borderColor: activeReviewOpen ? 'var(--accent)' : 'var(--border-strong)',
            color: activeReviewOpen ? 'var(--accent-contrast)' : 'var(--text-primary)',
          }}
        >
          <FileDiff className="w-3.5 h-3.5" aria-hidden="true" />
          <span>Review</span>
        </button>
      </div>

      <ul className="m-0 p-0 list-none divide-y" style={{ borderColor: 'var(--border-subtle)' }}>
        {changes.files.map((file) => {
          const { name, dir } = formatPathDirectory(file.path, 24);
          return (
            <li key={file.path} style={{ borderColor: 'var(--border-subtle)' }}>
              <button
                type="button"
                onClick={() => onOpenReview(file.path)}
                title={file.path}
                className="w-full flex items-center justify-between gap-3 px-3.5 py-2 text-left text-xs cursor-pointer transition-colors hover:opacity-90"
                style={{
                  backgroundColor: 'transparent',
                  color: 'var(--text-primary)',
                }}
              >
                <div className="flex items-center gap-2 min-w-0">
                  <FileIcon path={file.path} action={file.action} />
                  <span className="font-medium truncate">{name}</span>
                  {dir && (
                    <span
                      className="text-[11px] font-mono truncate opacity-70"
                      style={{ color: 'var(--text-muted)' }}
                    >
                      {dir}
                    </span>
                  )}
                </div>

                <div className="flex items-center gap-1.5 font-mono text-[11px] tabular-nums shrink-0">
                  <span className="font-semibold" style={{ color: 'var(--diff-add-fg)' }}>
                    +{file.added}
                  </span>
                  <span className="font-semibold" style={{ color: 'var(--diff-del-fg)' }}>
                    -{file.deleted}
                  </span>
                </div>
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
});
