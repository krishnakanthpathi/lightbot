import { PanelLeft, Plus } from 'lucide-react';

interface HeaderBarProps {
  title: string;
  sidebarOpen: boolean;
  onToggleSidebar: () => void;
  onNewChat: () => void;
}

export function HeaderBar({
  title,
  sidebarOpen,
  onToggleSidebar,
  onNewChat,
}: HeaderBarProps) {
  return (
    <header
      className="flex items-center justify-between gap-3 px-3.5 py-2 border-b shrink-0 min-h-[48px]"
      style={{
        backgroundColor: 'var(--bg-page)',
        borderColor: 'var(--border-subtle)',
      }}
    >
      <div className="flex items-center gap-2.5 min-w-0">
        <button
          type="button"
          onClick={onToggleSidebar}
          aria-label={sidebarOpen ? 'Hide sidebar' : 'Show sidebar'}
          aria-expanded={sidebarOpen}
          className="inline-flex items-center justify-center rounded-lg border min-w-[34px] min-h-[34px] cursor-pointer"
          style={{
            backgroundColor: 'var(--bg-surface)',
            borderColor: 'var(--border-subtle)',
            color: 'var(--text-primary)',
          }}
        >
          <PanelLeft className="w-4 h-4" aria-hidden="true" />
        </button>

        <h1 className="text-sm font-semibold tracking-tight m-0 truncate">
          {title}
        </h1>
      </div>

      {!sidebarOpen && (
        <button
          type="button"
          onClick={onNewChat}
          className="inline-flex items-center gap-1.5 px-2.5 py-1.5 rounded-lg text-xs font-medium border cursor-pointer min-h-[34px] shrink-0"
          style={{
            backgroundColor: 'var(--bg-surface)',
            borderColor: 'var(--border-subtle)',
            color: 'var(--text-primary)',
          }}
        >
          <Plus className="w-3.5 h-3.5" aria-hidden="true" />
          <span>New chat</span>
        </button>
      )}
    </header>
  );
}
