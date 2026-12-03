import { useCallback, useEffect, useState } from 'react';
import type { LightBotMessage } from '../components/MessagePart';

export interface Conversation {
  id: string;
  title: string;
  pinned: boolean;
  updatedAt: number;
  messages: LightBotMessage[];
}

const CONVERSATIONS_KEY = 'lightbot-conversations-v1';
const ACTIVE_CHAT_KEY = 'lightbot-active-chat-v1';
const DEFAULT_TITLE = 'New Conversation';

function makeEmptyConversation(): Conversation {
  return {
    id: crypto.randomUUID(),
    title: DEFAULT_TITLE,
    pinned: false,
    updatedAt: Date.now(),
    messages: [],
  };
}

function deriveTitle(messages: LightBotMessage[]): string {
  const firstUser = messages.find((m) => m.role === 'user');
  if (!firstUser) return DEFAULT_TITLE;
  const raw = firstUser.parts
    .filter((p) => p.type === 'text')
    .map((p) => p.text)
    .join(' ')
    .replace(/\s+/g, ' ')
    .trim();
  if (raw) {
    return raw.length > 44 ? `${raw.slice(0, 44).trimEnd()}…` : raw;
  }
  const hasFile = firstUser.parts.some((p) => p.type === 'file');
  return hasFile ? 'Image attachment' : DEFAULT_TITLE;
}

function loadConversations(): Conversation[] {
  try {
    const raw = window.localStorage.getItem(CONVERSATIONS_KEY);
    if (!raw) return [makeEmptyConversation()];
    const parsed = JSON.parse(raw);
    if (!Array.isArray(parsed) || parsed.length === 0) {
      return [makeEmptyConversation()];
    }
    return parsed as Conversation[];
  } catch {
    return [makeEmptyConversation()];
  }
}

export function useConversations() {
  const [conversations, setConversations] = useState<Conversation[]>(loadConversations);
  const [activeId, setActiveId] = useState<string>(() => {
    const saved = window.localStorage.getItem(ACTIVE_CHAT_KEY);
    return saved || '';
  });

  const activeConversation =
    conversations.find((c) => c.id === activeId) ?? conversations[0];

  useEffect(() => {
    if (activeConversation && activeConversation.id !== activeId) {
      setActiveId(activeConversation.id);
    }
  }, [activeConversation, activeId]);

  useEffect(() => {
    try {
      window.localStorage.setItem(CONVERSATIONS_KEY, JSON.stringify(conversations));
      if (activeConversation) {
        window.localStorage.setItem(ACTIVE_CHAT_KEY, activeConversation.id);
      }
    } catch {
      // Ignore storage write errors
    }
  }, [conversations, activeConversation]);

  const createConversation = useCallback(() => {
    setConversations((prev) => {
      const current = prev.find((c) => c.id === activeId) ?? prev[0];
      if (current && current.messages.length === 0) {
        setActiveId(current.id);
        return prev;
      }
      const next = makeEmptyConversation();
      setActiveId(next.id);
      return [next, ...prev];
    });
  }, [activeId]);

  const selectConversation = useCallback((id: string) => {
    setActiveId(id);
  }, []);

  const syncMessages = useCallback((chatId: string, messages: LightBotMessage[]) => {
    setConversations((prev) => {
      const target = prev.find((c) => c.id === chatId);
      if (!target) return prev;
      if (
        target.messages === messages ||
        (target.messages.length === 0 && messages.length === 0)
      ) {
        return prev;
      }
      return prev.map((c) => {
        if (c.id !== chatId) return c;
        const nextTitle =
          c.title === DEFAULT_TITLE ? deriveTitle(messages) : c.title;
        const countChanged = messages.length !== c.messages.length;
        return {
          ...c,
          title: nextTitle,
          updatedAt: countChanged ? Date.now() : c.updatedAt,
          messages,
        };
      });
    });
  }, []);

  const togglePin = useCallback((chatId: string) => {
    setConversations((prev) =>
      prev.map((c) => (c.id === chatId ? { ...c, pinned: !c.pinned } : c)),
    );
  }, []);

  const deleteConversation = useCallback(
    (chatId: string) => {
      setConversations((prev) => {
        const remaining = prev.filter((c) => c.id !== chatId);
        if (remaining.length === 0) {
          const fresh = makeEmptyConversation();
          setActiveId(fresh.id);
          return [fresh];
        }
        if (activeId === chatId) {
          setActiveId(remaining[0].id);
        }
        return remaining;
      });
    },
    [activeId],
  );

  const clearAllConversations = useCallback(() => {
    const fresh = makeEmptyConversation();
    setConversations([fresh]);
    setActiveId(fresh.id);
  }, []);

  return {
    conversations,
    activeConversation,
    createConversation,
    selectConversation,
    syncMessages,
    togglePin,
    deleteConversation,
    clearAllConversations,
  };
}
