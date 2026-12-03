import {
  ChevronDown,
  ChevronRight,
  ChevronsDown,
  ChevronsUp,
  FileCode2,
  FilePlus2,
  FileText,
  X,
} from 'lucide-react';
import { memo, useEffect, useMemo, useRef, useState } from 'react';
import type { DiffSegment, FileChangeEntry, ReviewTarget } from '../types/changes';
import { formatPathDirectory, highlightLines, languageFromPath } from '../utils/highlight';

interface ReviewDiffPaneProps {
  review: ReviewTarget;
  onClose: () => void;
  onSelectFile?: (path: string) => void;
}

interface GapExpansion {
  top: number;
  bottom: number;
}

function FileBadgeIcon({ path, action }: { path: string; action: string }) {
  if (action === 'created') {
    return <FilePlus2 className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--status-success)' }} aria-hidden="true" />;
  }
  const ext = path.split('.').pop()?.toLowerCase() || '';
  if (['ts', 'tsx', 'js', 'jsx', 'rs', 'py', 'go', 'css', 'html', 'json'].includes(ext)) {
    return <FileCode2 className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--hl-type)' }} aria-hidden="true" />;
  }
  return <FileText className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--text-muted)' }} aria-hidden="true" />;
}

interface DiffFileSectionProps {
  file: FileChangeEntry;
  isActive: boolean;
  collapsed: boolean;
  onToggleCollapse: () => void;
  sectionRef: (el: HTMLElement | null) => void;
}

const DiffFileSection = memo(function DiffFileSection({
  file,
  isActive,
  collapsed,
  onToggleCollapse,
  sectionRef,
}: DiffFileSectionProps) {
  const [expansions, setExpansions] = useState<Record<number, GapExpansion>>({});
  const lang = useMemo(() => languageFromPath(file.path), [file.path]);
  const { name, dir } = useMemo(() => {
    const parts = file.path.split('/');
    const fileName = parts.pop() || file.path;
    return { name: fileName, dir: parts.join('/') };
  }, [file.path]);

  // Highlight each segment's lines once per file/segment update.
  const segmentHighlights = useMemo(() => {
    return file.segments.map((seg) => {
      if (seg.kind === 'hunk') {
        return highlightLines(
          seg.lines.map((l) => l.text),
          lang,
        );
      }
      return highlightLines(seg.lines, lang);
    });
  }, [file.segments, lang]);

  const expandGap = (segIdx: number, mode: 'all' | 'top10' | 'bottom10', totalLines: number) => {
    setExpansions((prev) => {
      const cur = prev[segIdx] ?? { top: 0, bottom: 0 };
      const remaining = Math.max(0, totalLines - cur.top - cur.bottom);
      if (remaining === 0) return prev;
      if (mode === 'all') {
        return { ...prev, [segIdx]: { top: totalLines, bottom: 0 } };
      }
      const step = Math.min(10, remaining);
      if (mode === 'top10') {
        return { ...prev, [segIdx]: { top: cur.top + step, bottom: cur.bottom } };
      }
      return { ...prev, [segIdx]: { top: cur.top, bottom: cur.bottom + step } };
    });
  };

  return (
    <section
      ref={sectionRef}
      aria-label={`Diff for ${file.path}`}
      className="diff-file-card rounded-xl border overflow-hidden scroll-mt-2"
      style={{
        borderColor: isActive ? 'var(--border-strong)' : 'var(--code-border)',
        backgroundColor: 'var(--code-bg)',
      }}
    >
      <header
        className="sticky top-0 z-10 flex items-center justify-between gap-2 px-3 py-2 border-b"
        style={{
          backgroundColor: 'var(--code-header-bg)',
          borderColor: 'var(--code-border)',
        }}
      >
        <button
          type="button"
          onClick={onToggleCollapse}
          aria-expanded={!collapsed}
          className="flex items-center gap-2 min-w-0 text-left cursor-pointer"
          style={{ color: 'var(--code-fg)' }}
        >
          {collapsed ? (
            <ChevronRight className="w-3.5 h-3.5 shrink-0 opacity-75" aria-hidden="true" />
          ) : (
            <ChevronDown className="w-3.5 h-3.5 shrink-0 opacity-75" aria-hidden="true" />
          )}
          <FileBadgeIcon path={file.path} action={file.action} />
          <span className="text-xs font-medium truncate">{name}</span>
          {dir && (
            <span
              className="text-[11px] font-mono truncate opacity-65"
              style={{ color: 'var(--hl-comment)' }}
              title={file.path}
            >
              {dir}
            </span>
          )}
        </button>

        <div className="flex items-center gap-2 font-mono text-[11px] tabular-nums shrink-0">
          {file.action === 'created' && (
            <span
              className="px-1.5 py-0.5 rounded text-[10px] font-sans font-medium"
              style={{
                backgroundColor: 'var(--diff-add-row-bg)',
                color: '#50fa7b',
              }}
            >
              New
            </span>
          )}
          <span className="font-semibold" style={{ color: '#50fa7b' }}>
            +{file.added}
          </span>
          <span className="font-semibold" style={{ color: '#ff6b6b' }}>
            -{file.deleted}
          </span>
        </div>
      </header>

      {!collapsed && (
        <div className="code-viewer diff-scrollport overflow-x-auto text-[12px] leading-[1.55] font-mono">
          {file.segments.length === 0 ? (
            <div className="px-4 py-3 text-xs font-sans" style={{ color: 'var(--hl-comment)' }}>
              No line differences to display.
            </div>
          ) : (
            <div className="min-w-full w-max">
              {file.segments.map((seg: DiffSegment, segIdx: number) => {
                const nodes = segmentHighlights[segIdx] || [];
                if (seg.kind === 'hunk') {
                  return (
                    <div key={`hunk-${segIdx}`}>
                      {seg.lines.map((line, lineIdx) => {
                        const isAdd = line.kind === 'add';
                        const isDel = line.kind === 'del';
                        const rowBg = isAdd
                          ? 'var(--diff-add-row-bg)'
                          : isDel
                            ? 'var(--diff-del-row-bg)'
                            : 'transparent';
                        const gutterBg = isAdd
                          ? 'var(--diff-add-gutter-bg)'
                          : isDel
                            ? 'var(--diff-del-gutter-bg)'
                            : 'transparent';
                        const sign = isAdd ? '+' : isDel ? '-' : ' ';
                        const lineNum = line.new_line ?? line.old_line ?? '';

                        return (
                          <div
                            key={`l-${segIdx}-${lineIdx}`}
                            className="flex items-stretch"
                            style={{ backgroundColor: rowBg }}
                          >
                            <span
                              aria-hidden="true"
                              className="w-11 px-2 text-right select-none shrink-0 tabular-nums opacity-70"
                              style={{
                                backgroundColor: gutterBg,
                                color: 'var(--hl-comment)',
                              }}
                            >
                              {lineNum}
                            </span>
                            <span
                              aria-hidden="true"
                              className="w-5 text-center select-none shrink-0 font-semibold"
                              style={{
                                backgroundColor: gutterBg,
                                color: isAdd
                                  ? '#50fa7b'
                                  : isDel
                                    ? '#ff6b6b'
                                    : 'transparent',
                              }}
                            >
                              {sign}
                            </span>
                            <span className="hljs px-2 pr-4 whitespace-pre flex-1">
                              {nodes[lineIdx] ?? (line.text || ' ')}
                            </span>
                          </div>
                        );
                      })}
                    </div>
                  );
                }

                // Expandable unchanged context gap
                const exp = expansions[segIdx] ?? { top: 0, bottom: 0 };
                const totalInline = seg.lines.length;
                const topCount = Math.min(exp.top, totalInline);
                const bottomCount = Math.min(exp.bottom, Math.max(0, totalInline - topCount));
                const remaining = Math.max(0, seg.hidden_count - topCount - bottomCount);
                const canStep = totalInline > 0 && remaining > 0 && !seg.truncated;
                const isFirstSeg = segIdx === 0;
                const isLastSeg = segIdx === file.segments.length - 1;

                return (
                  <div key={`gap-${segIdx}`}>
                    {topCount > 0 &&
                      seg.lines.slice(0, topCount).map((raw, i) => (
                        <div key={`gt-${segIdx}-${i}`} className="flex items-stretch">
                          <span
                            aria-hidden="true"
                            className="w-11 px-2 text-right select-none shrink-0 tabular-nums opacity-70"
                            style={{ color: 'var(--hl-comment)' }}
                          >
                            {seg.start_new_line + i}
                          </span>
                          <span aria-hidden="true" className="w-5 select-none shrink-0" />
                          <span className="hljs px-2 pr-4 whitespace-pre flex-1">
                            {nodes[i] ?? (raw || ' ')}
                          </span>
                        </div>
                      ))}

                    {remaining > 0 && (
                      <div
                        className="border-y"
                        style={{
                          backgroundColor: 'var(--code-header-bg)',
                          borderColor: 'var(--code-border)',
                        }}
                      >
                        <div
                          className="sticky left-0 flex items-center justify-center gap-2 px-3 py-1 font-sans text-[11px]"
                          style={{
                            width: '100cqi',
                            maxWidth: '100%',
                            color: 'var(--hl-comment)',
                          }}
                        >
                          {canStep && !isFirstSeg && (
                            <button
                              type="button"
                              onClick={() => expandGap(segIdx, 'top10', totalInline)}
                              title="Show 10 lines down"
                              className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border text-[10px] cursor-pointer hover:opacity-90"
                              style={{
                                backgroundColor: 'var(--code-bg)',
                                borderColor: 'var(--code-border)',
                                color: 'var(--code-fg)',
                              }}
                            >
                              <ChevronsDown className="w-3 h-3" aria-hidden="true" />
                              <span>+10</span>
                            </button>
                          )}

                          {canStep ? (
                            <button
                              type="button"
                              onClick={() => expandGap(segIdx, 'all', totalInline)}
                              className="px-2 py-0.5 rounded border text-[11px] font-medium cursor-pointer hover:opacity-90"
                              style={{
                                backgroundColor: 'var(--code-bg)',
                                borderColor: 'var(--code-border)',
                                color: 'var(--code-fg)',
                              }}
                            >
                              +{remaining} more {remaining === 1 ? 'line' : 'lines'}
                            </button>
                          ) : (
                            <span>
                              +{remaining} hidden {remaining === 1 ? 'line' : 'lines'}
                            </span>
                          )}

                          {canStep && !isLastSeg && (
                            <button
                              type="button"
                              onClick={() => expandGap(segIdx, 'bottom10', totalInline)}
                              title="Show 10 lines up"
                              className="inline-flex items-center gap-0.5 px-1.5 py-0.5 rounded border text-[10px] cursor-pointer hover:opacity-90"
                              style={{
                                backgroundColor: 'var(--code-bg)',
                                borderColor: 'var(--code-border)',
                                color: 'var(--code-fg)',
                              }}
                            >
                              <ChevronsUp className="w-3 h-3" aria-hidden="true" />
                              <span>+10</span>
                            </button>
                          )}
                        </div>
                      </div>
                    )}

                    {bottomCount > 0 &&
                      seg.lines.slice(totalInline - bottomCount).map((raw, idx) => {
                        const actualIdx = totalInline - bottomCount + idx;
                        return (
                          <div key={`gb-${segIdx}-${actualIdx}`} className="flex items-stretch">
                            <span
                              aria-hidden="true"
                              className="w-11 px-2 text-right select-none shrink-0 tabular-nums opacity-70"
                              style={{ color: 'var(--hl-comment)' }}
                            >
                              {seg.start_new_line + actualIdx}
                            </span>
                            <span aria-hidden="true" className="w-5 select-none shrink-0" />
                            <span className="hljs px-2 pr-4 whitespace-pre flex-1">
                              {nodes[actualIdx] ?? (raw || ' ')}
                            </span>
                          </div>
                        );
                      })}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </section>
  );
});

/**
 * Antigravity-style right split-pane showing the turn prompt header, scrollable inline diffs
 * with expandable context gaps, and the `Agent Edits` file-jump sidebar.
 */
export function ReviewDiffPane({
  review,
  onClose,
  onSelectFile,
}: ReviewDiffPaneProps) {
  const [activePath, setActivePath] = useState<string>(
    review.selectedPath || review.changes.files[0]?.path || '',
  );
  const [collapsedMap, setCollapsedMap] = useState<Record<string, boolean>>({});
  const sectionRefs = useRef<Record<string, HTMLElement | null>>({});

  useEffect(() => {
    const nextPath = review.selectedPath || review.changes.files[0]?.path || '';
    if (!nextPath) return;
    setActivePath(nextPath);
    const el = sectionRefs.current[nextPath];
    if (el) {
      el.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }, [review.selectedPath, review.messageId, review.changes.files]);

  const handleJump = (path: string) => {
    setActivePath(path);
    setCollapsedMap((prev) => ({ ...prev, [path]: false }));
    onSelectFile?.(path);
    requestAnimationFrame(() => {
      sectionRefs.current[path]?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    });
  };

  return (
    <aside
      aria-label="Review file changes"
      className="fixed inset-0 z-30 lg:static lg:z-auto h-full min-h-0 flex flex-col border-l shrink-0 w-full lg:w-[52%] xl:w-[54%] max-w-none lg:max-w-[920px]"
      style={{
        backgroundColor: 'var(--bg-page)',
        borderColor: 'var(--border-subtle)',
      }}
    >
      {/* Top `For Turn` bar */}
      <div
        className="flex items-center justify-between gap-3 px-3.5 py-2 border-b shrink-0 min-h-[48px]"
        style={{
          backgroundColor: 'var(--bg-surface)',
          borderColor: 'var(--border-subtle)',
        }}
      >
        <div className="flex items-center gap-2 min-w-0 text-xs">
          <span
            className="px-2 py-0.5 rounded-md border font-medium shrink-0"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-primary)',
            }}
          >
            For Turn
          </span>
          <span className="truncate" style={{ color: 'var(--text-muted)' }} title={review.turnPrompt}>
            {review.turnPrompt || 'Agent file changes'}
          </span>
        </div>

        <div className="flex items-center gap-3 shrink-0">
          <div className="hidden sm:flex items-center gap-1.5 font-mono text-[11px] tabular-nums">
            <span className="font-semibold" style={{ color: 'var(--diff-add-fg)' }}>
              +{review.changes.total_added}
            </span>
            <span className="font-semibold" style={{ color: 'var(--diff-del-fg)' }}>
              -{review.changes.total_deleted}
            </span>
          </div>

          <button
            type="button"
            onClick={onClose}
            aria-label="Close review pane"
            className="inline-flex items-center justify-center rounded-lg border min-w-[30px] min-h-[30px] cursor-pointer"
            style={{
              backgroundColor: 'var(--bg-elevated)',
              borderColor: 'var(--border-subtle)',
              color: 'var(--text-primary)',
            }}
          >
            <X className="w-3.5 h-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      {/* Main diff body + `Agent Edits` jump sidebar */}
      <div className="flex-1 min-h-0 flex overflow-hidden">
        <div className="flex-1 min-w-0 overflow-y-auto p-3 space-y-3">
          {review.changes.files.map((file) => (
            <DiffFileSection
              key={file.path}
              file={file}
              isActive={activePath === file.path}
              collapsed={Boolean(collapsedMap[file.path])}
              onToggleCollapse={() =>
                setCollapsedMap((prev) => ({
                  ...prev,
                  [file.path]: !prev[file.path],
                }))
              }
              sectionRef={(el) => {
                sectionRefs.current[file.path] = el;
              }}
            />
          ))}
        </div>

        <nav
          aria-label="Agent Edits"
          className="hidden md:flex flex-col w-48 lg:w-52 shrink-0 border-l overflow-y-auto p-2.5"
          style={{
            backgroundColor: 'var(--bg-sidebar)',
            borderColor: 'var(--border-subtle)',
          }}
        >
          <div
            className="text-[11px] font-semibold uppercase tracking-wider px-2 py-1.5 mb-1"
            style={{ color: 'var(--text-muted)' }}
          >
            Agent Edits
          </div>
          <ul className="m-0 p-0 list-none space-y-1">
            {review.changes.files.map((file) => {
              const { name, dir } = formatPathDirectory(file.path, 14);
              const selected = activePath === file.path;
              return (
                <li key={file.path}>
                  <button
                    type="button"
                    onClick={() => handleJump(file.path)}
                    title={file.path}
                    className="w-full flex items-center justify-between gap-2 px-2 py-1.5 rounded-lg text-left text-xs cursor-pointer transition-colors"
                    style={{
                      backgroundColor: selected ? 'var(--bg-hover)' : 'transparent',
                      color: 'var(--text-primary)',
                    }}
                  >
                    <div className="flex items-center gap-1.5 min-w-0">
                      <FileBadgeIcon path={file.path} action={file.action} />
                      <span className="font-medium truncate">{name}</span>
                    </div>
                    {dir && (
                      <span
                        className="text-[10px] font-mono truncate opacity-65 shrink-0 max-w-[64px]"
                        style={{ color: 'var(--text-muted)' }}
                      >
                        {dir}
                      </span>
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
        </nav>
      </div>
    </aside>
  );
}
