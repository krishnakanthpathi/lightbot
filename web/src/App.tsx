import { useChat } from '@ai-sdk/react';
import { DefaultChatTransport } from 'ai';
import { useEffect, useMemo, useState } from 'react';
import { ChatComposer } from './components/ChatComposer';
import { HeaderBar } from './components/HeaderBar';
import { MessageList } from './components/MessageList';
import type { LightBotMessage } from './components/MessagePart';
import { SettingsModal } from './components/SettingsModal';
import { Sidebar } from './components/Sidebar';
import { useConfig } from './hooks/useConfig';
import { type Conversation, useConversations } from './hooks/useConversations';
import { usePreferences } from './hooks/usePreferences';
import type {
  BotConfig,
  ConversationStepsPreference,
  ConversationWidthPreference,
  SendShortcut,
} from './types/config';

interface ChatWorkspaceProps {
  conversation: Conversation;
  config: BotConfig | null;
  availableModels: string[];
  fetchingModels: boolean;
  defaultThoughtsOpen: boolean;
  conversationSteps: ConversationStepsPreference;
  conversationWidth: ConversationWidthPreference;
  autoScroll: boolean;
  density: 'comfortable' | 'compact';
  sendShortcut: SendShortcut;
  onFetchModels: () => void;
  onSelectModel: (model: string) => Promise<void>;
  onOpenModelSettings: () => void;
  onSyncMessages: (chatId: string, messages: LightBotMessage[]) => void;
}

function ChatWorkspace({
  conversation,
  config,
  availableModels,
  fetchingModels,
  defaultThoughtsOpen,
  conversationSteps,
  conversationWidth,
  autoScroll,
  density,
  sendShortcut,
  onFetchModels,
  onSelectModel,
  onOpenModelSettings,
  onSyncMessages,
}: ChatWorkspaceProps) {
  const [input, setInput] = useState('');

  const transport = useMemo(
    () => new DefaultChatTransport({ api: '/api/chat' }),
    [],
  );

  const {
    messages,
    sendMessage,
    regenerate,
    status,
    stop,
    error,
    clearError,
  } = useChat<LightBotMessage>({
    id: conversation.id,
    messages: conversation.messages,
    transport,
  });

  useEffect(() => {
    if (messages !== conversation.messages) {
      onSyncMessages(conversation.id, messages);
    }
  }, [conversation.id, conversation.messages, messages, onSyncMessages]);

  const handleSend = () => {
    const trimmed = input.trim();
    if (!trimmed) return;
    clearError();
    void sendMessage({ text: trimmed });
    setInput('');
  };

  const handleSelectStarter = (prompt: string) => {
    clearError();
    void sendMessage({ text: prompt });
  };

  return (
    <>
      <MessageList
        messages={messages}
        status={status}
        error={error}
        defaultThoughtsOpen={defaultThoughtsOpen}
        conversationSteps={conversationSteps}
        conversationWidth={conversationWidth}
        autoScroll={autoScroll}
        density={density}
        onRetry={() => void regenerate()}
        onSelectStarter={handleSelectStarter}
      />

      <ChatComposer
        input={input}
        onChange={setInput}
        onSubmit={handleSend}
        onStop={() => void stop()}
        status={status}
        config={config}
        availableModels={availableModels}
        fetchingModels={fetchingModels}
        conversationWidth={conversationWidth}
        sendShortcut={sendShortcut}
        onFetchModels={onFetchModels}
        onSelectModel={onSelectModel}
        onOpenModelSettings={onOpenModelSettings}
      />
    </>
  );
}

export function App() {
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<'general' | 'models'>('general');

  const {
    prefs,
    effectiveIsDark,
    updatePref,
    selectDarkPreset,
    selectLightPreset,
    updateThemeColor,
  } = usePreferences();
  const {
    conversations,
    activeConversation,
    createConversation,
    selectConversation,
    syncMessages,
    togglePin,
    deleteConversation,
    clearAllConversations,
  } = useConversations();

  const {
    config,
    error: configError,
    availableModels,
    modelsError,
    fetchingModels,
    saveConfig,
    fetchModels,
    clearModels,
  } = useConfig();

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === ',') {
        e.preventDefault();
        setSettingsTab('general');
        setSettingsOpen(true);
      } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'b') {
        e.preventDefault();
        updatePref('sidebarOpen', !prefs.sidebarOpen);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [prefs.sidebarOpen, updatePref]);

  const handleSelectModel = async (model: string) => {
    await saveConfig({ openai_model: model });
  };

  const openSettingsAt = (tab: 'general' | 'models') => {
    setSettingsTab(tab);
    setSettingsOpen(true);
  };

  return (
    <div className="h-dvh flex overflow-hidden">
      <Sidebar
        open={prefs.sidebarOpen}
        conversations={conversations}
        activeId={activeConversation.id}
        onNewChat={createConversation}
        onSelectChat={selectConversation}
        onTogglePin={togglePin}
        onDeleteChat={deleteConversation}
        onOpenSettings={() => openSettingsAt('general')}
      />

      <div className="flex-1 min-w-0 flex flex-col">
        <HeaderBar
          title={
            activeConversation.messages.length === 0
              ? 'LightBot'
              : activeConversation.title
          }
          sidebarOpen={prefs.sidebarOpen}
          onToggleSidebar={() => updatePref('sidebarOpen', !prefs.sidebarOpen)}
          onNewChat={createConversation}
        />

        {configError && (
          <div
            role="alert"
            className="px-4 py-2 text-xs text-center border-b"
            style={{
              backgroundColor: 'var(--bg-surface)',
              borderColor: 'var(--status-error)',
              color: 'var(--status-error)',
            }}
          >
            Backend config unreachable ({configError}). Start backend with{' '}
            <code>cargo run -- serve</code>.
          </div>
        )}

        <ChatWorkspace
          key={activeConversation.id}
          conversation={activeConversation}
          config={config}
          availableModels={availableModels}
          fetchingModels={fetchingModels}
          defaultThoughtsOpen={prefs.defaultThoughtsOpen}
          conversationSteps={prefs.conversationSteps}
          conversationWidth={prefs.conversationWidth}
          autoScroll={prefs.autoScroll}
          density={prefs.density}
          sendShortcut={prefs.sendShortcut}
          onFetchModels={() => void fetchModels()}
          onSelectModel={handleSelectModel}
          onOpenModelSettings={() => openSettingsAt('models')}
          onSyncMessages={syncMessages}
        />
      </div>

      <SettingsModal
        open={settingsOpen}
        initialTab={settingsTab}
        config={config}
        availableModels={availableModels}
        modelsError={modelsError}
        fetchingModels={fetchingModels}
        prefs={prefs}
        effectiveIsDark={effectiveIsDark}
        onUpdatePref={updatePref}
        onSelectDarkPreset={selectDarkPreset}
        onSelectLightPreset={selectLightPreset}
        onUpdateThemeColor={updateThemeColor}
        onClearAllChats={clearAllConversations}
        onFetchModels={(opts) => void fetchModels(opts)}
        onClearModels={clearModels}
        onSaveConfig={saveConfig}
        onClose={() => setSettingsOpen(false)}
      />
    </div>
  );
}

export default App;
