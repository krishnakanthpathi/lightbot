import { MessageSquare, Pin, Plus, Settings, Trash2 } from 'lucide-react';
import type { Conversation } from '../hooks/useConversations';

interface SidebarProps {
  open: boolean;
  conversations: Conversation[];
  activeId: string;
  onNewChat: () => void;
  onSelectChat: (id: string) => void;
  onTogglePin: (id: string) => void;
  onDeleteChat: (id: string) => void;
  onOpenSettings: () => void;
}

export function Sidebar({
  open,
  conversations,
  activeId,
  onNewChat,
  onSelectChat,
  onTogglePin,
  onDeleteChat,
  onOpenSettings,
}: SidebarProps) {
  if (!open) {
    return null;
  }

  const pinned = conversations.filter((c) => c.pinned);
  const regular = conversations.filter((c) => !c.pinned);

  const renderItem = (conv: Conversation) => {
    const isActive = conv.id === activeId;
    return (
      <li key={conv.id} className="group relative flex items-center">
        <button
          type="button"
          onClick={() => onSelectChat(conv.id)}
          className="w-full flex items-center gap-2 pl-2.5 pr-14 py-1.5 rounded-lg text-left text-[13px] transition-colors cursor-pointer min-h-[34px] truncate"
          style={{
            backgroundColor: isActive ? 'var(--bg-hover)' : 'transparent',
            color: isActive ? 'var(--text-primary)' : 'var(--text-muted)',
            fontWeight: isActive ? 500 : 400,
          }}
        >
          <MessageSquare className="w-3.5 h-3.5 shrink-0 opacity-75" aria-hidden="true" />
          <span className="truncate">{conv.title}</span>
        </button>

        <div className="absolute right-1 flex items-center gap-0.5 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 transition-opacity">
          <button
            type="button"
            onClick={() => onTogglePin(conv.id)}
            aria-label={conv.pinned ? `Unpin ${conv.title}` : `Pin ${conv.title}`}
            className="inline-flex items-center justify-center rounded p-1 min-w-[26px] min-h-[26px] cursor-pointer"
            style={{
              color: conv.pinned ? 'var(--text-primary)' : 'var(--text-muted)',
            }}
          >
            <Pin className="w-3 h-3" aria-hidden="true" />
          </button>
          <button
            type="button"
            onClick={() => onDeleteChat(conv.id)}
            aria-label={`Delete ${conv.title}`}
            className="inline-flex items-center justify-center rounded p-1 min-w-[26px] min-h-[26px] cursor-pointer"
            style={{ color: 'var(--text-muted)' }}
          >
            <Trash2 className="w-3 h-3" aria-hidden="true" />
          </button>
        </div>
      </li>
    );
  };

  return (
    <aside
      aria-label="Conversations"
      className="fixed inset-y-0 left-0 z-30 md:static w-[250px] shrink-0 h-full flex flex-col border-r select-none shadow-xl md:shadow-none"
      style={{
        backgroundColor: 'var(--bg-sidebar)',
        borderColor: 'var(--border-subtle)',
      }}
    >
      <div className="p-2.5 shrink-0">
        <button
          type="button"
          onClick={onNewChat}
          className="w-full flex items-center gap-2 px-2.5 py-2 rounded-lg text-[13px] font-medium border transition-colors cursor-pointer min-h-[36px]"
          style={{
            backgroundColor: 'var(--bg-surface)',
            borderColor: 'var(--border-subtle)',
            color: 'var(--text-primary)',
          }}
        >
          <Plus className="w-4 h-4 shrink-0" aria-hidden="true" />
          <span>New Conversation</span>
        </button>
      </div>

      <nav
        aria-label="Chat history"
        className="flex-1 min-h-0 overflow-y-auto px-2 pb-3 space-y-4"
      >
        {pinned.length > 0 && (
          <div>
            <p
              className="px-2.5 mb-1 text-[11px] font-medium uppercase tracking-wider"
              style={{ color: 'var(--text-muted)' }}
            >
              Pinned Conversations
            </p>
            <ul className="space-y-0.5 m-0 p-0 list-none">
              {pinned.map(renderItem)}
            </ul>
          </div>
        )}

        <div>
          <p
            className="px-2.5 mb-1 text-[11px] font-medium uppercase tracking-wider"
            style={{ color: 'var(--text-muted)' }}
          >
            Conversations
          </p>
          <ul className="space-y-0.5 m-0 p-0 list-none">
            {regular.map(renderItem)}
          </ul>
        </div>
      </nav>

      <div
        className="p-2.5 border-t shrink-0"
        style={{ borderColor: 'var(--border-subtle)' }}
      >
        <button
          type="button"
          onClick={onOpenSettings}
          className="w-full flex items-center gap-2 px-2.5 py-2 rounded-lg text-[13px] font-medium transition-colors cursor-pointer min-h-[36px]"
          style={{ color: 'var(--text-primary)' }}
        >
          <Settings className="w-4 h-4 shrink-0" aria-hidden="true" />
          <span>Settings</span>
        </button>
      </div>
    </aside>
  );
}
