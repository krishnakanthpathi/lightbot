import { useChat } from '@ai-sdk/react';
import {
  DefaultChatTransport,
  type FileUIPart,
  isDynamicToolUIPart,
  isToolUIPart,
  lastAssistantMessageIsCompleteWithApprovalResponses,
  lastAssistantMessageIsCompleteWithToolCalls,
} from 'ai';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ChatComposer } from './components/ChatComposer';
import { HeaderBar } from './components/HeaderBar';
import { MessageList } from './components/MessageList';
import type { LightBotMessage } from './components/MessagePart';
import { ReviewDiffPane } from './components/ReviewDiffPane';
import { SettingsModal } from './components/SettingsModal';
import { Sidebar } from './components/Sidebar';
import { useConfig } from './hooks/useConfig';
import { type Conversation, useConversations } from './hooks/useConversations';
import { usePreferences } from './hooks/usePreferences';
import { useTools } from './hooks/useTools';
import type { ReviewTarget } from './types/changes';
import type {
  BotConfig,
  ConversationStepsPreference,
  ConversationWidthPreference,
  ModelCapabilities,
  PermissionPreset,
  SendShortcut,
} from './types/config';

interface ChatWorkspaceProps {
  conversation: Conversation;
  config: BotConfig | null;
  availableModels: string[];
  modelCapabilities: Record<string, ModelCapabilities>;
  fetchingModels: boolean;
  defaultThoughtsOpen: boolean;
  conversationSteps: ConversationStepsPreference;
  conversationWidth: ConversationWidthPreference;
  autoScroll: boolean;
  density: 'comfortable' | 'compact';
  sendShortcut: SendShortcut;
  globalPermissionPreset: PermissionPreset;
  onFetchModels: () => void;
  onSelectModel: (model: string) => Promise<void>;
  onOpenPermissionsSettings: () => void;
  onOpenModelSettings: () => void;
  onSyncMessages: (chatId: string, messages: LightBotMessage[]) => void;
}

const PENDING_TOOL_STATES = new Set([
  'input-streaming',
  'input-available',
  'approval-requested',
  'approval-responded',
]);

/**
 * Mark any unanswered question or pending tool approval in prior assistant
 * messages as skipped (not denied) before sending a new user chat message.
 */
function skipPendingToolParts(current: LightBotMessage[]): LightBotMessage[] {
  let changed = false;
  const next = current.map((msg) => {
    if (msg.role !== 'assistant') return msg;
    let msgChanged = false;
    const parts = msg.parts.map((part) => {
      if (!isDynamicToolUIPart(part) && !isToolUIPart(part)) {
        return part;
      }
      if (!PENDING_TOOL_STATES.has(part.state)) {
        return part;
      }
      msgChanged = true;
      changed = true;
      const toolName =
        ('toolName' in part && typeof part.toolName === 'string' && part.toolName) ||
        part.type.replace(/^tool-/, '');
      const output =
        toolName === 'ask_question'
          ? {
              skipped: true,
              note: 'User skipped the question by sending a new message.',
              answers: [],
            }
          : {
              skipped: true,
              note: 'Tool execution skipped because the user sent a new message instead of granting or denying permission.',
            };
      const baseInput = 'input' in part && part.input !== undefined ? part.input : {};
      if (isDynamicToolUIPart(part)) {
        return {
          type: 'dynamic-tool' as const,
          ...(part.dynamic === false ? { dynamic: false as const } : {}),
          toolName: part.toolName,
          toolCallId: part.toolCallId,
          ...(part.title !== undefined ? { title: part.title } : {}),
          ...(part.toolMetadata !== undefined ? { toolMetadata: part.toolMetadata } : {}),
          ...(part.providerExecuted !== undefined
            ? { providerExecuted: part.providerExecuted }
            : {}),
          input: baseInput,
          state: 'output-available' as const,
          output,
        };
      }
      return {
        type: part.type,
        toolCallId: part.toolCallId,
        ...(part.title !== undefined ? { title: part.title } : {}),
        ...(part.providerExecuted !== undefined
          ? { providerExecuted: part.providerExecuted }
          : {}),
        input: baseInput,
        state: 'output-available' as const,
        output,
      } as LightBotMessage['parts'][number];
    });
    return msgChanged ? { ...msg, parts } : msg;
  });
  return changed ? next : current;
}

function ChatWorkspace({
  conversation,
  config,
  availableModels,
  modelCapabilities,
  fetchingModels,
  defaultThoughtsOpen,
  conversationSteps,
  conversationWidth,
  autoScroll,
  density,
  sendShortcut,
  globalPermissionPreset,
  onFetchModels,
  onSelectModel,
  onOpenPermissionsSettings,
  onOpenModelSettings,
  onSyncMessages,
}: ChatWorkspaceProps) {
  const [input, setInput] = useState('');
  const [attachedImages, setAttachedImages] = useState<FileUIPart[]>([]);
  const [activeReview, setActiveReview] = useState<ReviewTarget | null>(null);
  const [localPermissionOverride, setLocalPermissionOverride] =
    useState<PermissionPreset | null>(null);

  const permissionPreset = localPermissionOverride ?? globalPermissionPreset;
  const permissionPresetRef = useRef(permissionPreset);
  permissionPresetRef.current = permissionPreset;

  const transport = useMemo(
    () =>
      new DefaultChatTransport({
        api: '/api/chat',
        body: () => ({ permission_preset: permissionPresetRef.current }),
      }),
    [],
  );

  const {
    messages,
    setMessages,
    sendMessage,
    regenerate,
    addToolApprovalResponse,
    addToolOutput,
    status,
    stop,
    error,
    clearError,
  } = useChat<LightBotMessage>({
    id: conversation.id,
    messages: conversation.messages,
    transport,
    sendAutomaticallyWhen: ({ messages: currentMessages }) => {
      if (lastAssistantMessageIsCompleteWithApprovalResponses({ messages: currentMessages })) {
        return true;
      }
      const last = currentMessages[currentMessages.length - 1];
      if (!last || last.role !== 'assistant') return false;
      const lastStepStart = last.parts.reduce(
        (acc, p, i) => (p.type === 'step-start' ? i : acc),
        -1,
      );
      const lastStepParts = last.parts.slice(lastStepStart + 1);
      const hasAskQuestionOutput = lastStepParts.some(
        (p) =>
          (p.type === 'dynamic-tool' || p.type === 'tool-ask_question') &&
          (('toolName' in p && p.toolName === 'ask_question') ||
            p.type === 'tool-ask_question') &&
          p.state === 'output-available',
      );
      return (
        hasAskQuestionOutput &&
        lastAssistantMessageIsCompleteWithToolCalls({ messages: currentMessages })
      );
    },
  });

  useEffect(() => {
    if (messages !== conversation.messages) {
      onSyncMessages(conversation.id, messages);
    }
  }, [conversation.id, conversation.messages, messages, onSyncMessages]);

  useEffect(() => {
    if (!activeReview) return;
    const msg = messages.find((m) => m.id === activeReview.messageId);
    const part = msg?.parts.find((p) => p.type === 'data-file-changes');
    if (part && part.type === 'data-file-changes' && part.data !== activeReview.changes) {
      setActiveReview((prev) => (prev ? { ...prev, changes: part.data } : null));
    }
  }, [messages, activeReview]);

  useEffect(() => {
    if (!activeReview) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setActiveReview(null);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [activeReview]);

  const handleSend = () => {
    const trimmed = input.trim();
    if (!trimmed && attachedImages.length === 0) return;
    clearError();
    setMessages(skipPendingToolParts);
    if (attachedImages.length > 0 && trimmed) {
      void sendMessage({ text: trimmed, files: attachedImages });
    } else if (attachedImages.length > 0) {
      void sendMessage({ files: attachedImages });
    } else {
      void sendMessage({ text: trimmed });
    }
    setInput('');
    setAttachedImages([]);
  };

  const handleSelectStarter = (prompt: string) => {
    clearError();
    setMessages(skipPendingToolParts);
    void sendMessage({ text: prompt });
  };

  return (
    <div className="flex-1 min-h-0 flex overflow-hidden">
      <div className="flex-1 min-w-0 flex flex-col">
        <MessageList
          messages={messages}
          status={status}
          error={error}
          defaultThoughtsOpen={defaultThoughtsOpen}
          conversationSteps={conversationSteps}
          conversationWidth={conversationWidth}
          autoScroll={autoScroll}
          density={density}
          activeReview={activeReview}
          onRetry={() => void regenerate()}
          onSelectStarter={handleSelectStarter}
          onApproveTool={(id, approved) =>
            void addToolApprovalResponse({ id, approved })
          }
          onAnswerQuestion={(toolCallId, output) =>
            void addToolOutput({ tool: 'ask_question' as never, toolCallId, output: output as never })
          }
          onOpenReview={setActiveReview}
        />

        <ChatComposer
          input={input}
          attachedImages={attachedImages}
          onChange={setInput}
          onAddImages={(parts) => setAttachedImages((prev) => [...prev, ...parts])}
          onRemoveImage={(idx) =>
            setAttachedImages((prev) => prev.filter((_, i) => i !== idx))
          }
          onSubmit={handleSend}
          onStop={() => void stop()}
          status={status}
          config={config}
          availableModels={availableModels}
          modelCapabilities={modelCapabilities}
          fetchingModels={fetchingModels}
          conversationWidth={conversationWidth}
          sendShortcut={sendShortcut}
          permissionPreset={permissionPreset}
          globalPermissionPreset={globalPermissionPreset}
          onFetchModels={onFetchModels}
          onSelectModel={onSelectModel}
          onSelectPermissionPreset={(preset) =>
            setLocalPermissionOverride(preset === globalPermissionPreset ? null : preset)
          }
          onOpenPermissionsSettings={onOpenPermissionsSettings}
          onOpenModelSettings={onOpenModelSettings}
        />
      </div>

      {activeReview && (
        <ReviewDiffPane
          review={activeReview}
          onClose={() => setActiveReview(null)}
          onSelectFile={(selectedPath) =>
            setActiveReview((prev) => (prev ? { ...prev, selectedPath } : null))
          }
        />
      )}
    </div>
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
    modelCapabilities,
    modelsError,
    fetchingModels,
    saveConfig,
    fetchModels,
    lookupModels,
    clearModels,
  } = useConfig();

  const {
    toolsState,
    loading: toolsLoading,
    saving: toolsSaving,
    error: toolsError,
    refreshTools,
    updateTools,
    refreshMcpServer,
  } = useTools();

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
    const detected = modelCapabilities[model]?.vision;
    await saveConfig({
      openai_model: model,
      ...(detected !== undefined
        ? { primary_model_vision: detected }
        : model !== config?.openai_model
          ? { primary_model_vision: false }
          : {}),
    });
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
          modelCapabilities={modelCapabilities}
          fetchingModels={fetchingModels}
          defaultThoughtsOpen={prefs.defaultThoughtsOpen}
          conversationSteps={prefs.conversationSteps}
          conversationWidth={prefs.conversationWidth}
          autoScroll={prefs.autoScroll}
          density={prefs.density}
          sendShortcut={prefs.sendShortcut}
          globalPermissionPreset={toolsState?.config.permission_preset ?? 'default'}
          onFetchModels={() => void fetchModels()}
          onSelectModel={handleSelectModel}
          onOpenPermissionsSettings={() => openSettingsAt('general')}
          onOpenModelSettings={() => openSettingsAt('models')}
          onSyncMessages={syncMessages}
        />
      </div>

      <SettingsModal
        open={settingsOpen}
        initialTab={settingsTab}
        config={config}
        availableModels={availableModels}
        modelCapabilities={modelCapabilities}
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
        onLookupModels={lookupModels}
        onClearModels={clearModels}
        onSaveConfig={saveConfig}
        toolsState={toolsState}
        toolsLoading={toolsLoading}
        toolsSaving={toolsSaving}
        toolsError={toolsError}
        onRefreshTools={refreshTools}
        onUpdateTools={updateTools}
        onRefreshMcp={refreshMcpServer}
        onClose={() => setSettingsOpen(false)}
      />
    </div>
  );
}

export default App;
