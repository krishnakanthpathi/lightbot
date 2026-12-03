import { Check, HelpCircle, SkipForward } from 'lucide-react';
import { memo, useMemo, useState } from 'react';

interface QuestionItem {
  question: string;
  options: string[];
  is_multi_select?: boolean;
}

interface QuestionAnswer {
  question: string;
  selected: string[];
  other?: string;
}

interface QuestionBoxPart {
  toolCallId: string;
  state: string;
  input?: unknown;
  output?: unknown;
  errorText?: string;
}

interface QuestionBoxProps {
  part: QuestionBoxPart;
  onSubmitAnswer?: (toolCallId: string, output: unknown) => void;
}

function toBoolean(value: unknown): boolean {
  if (typeof value === 'boolean') return value;
  if (typeof value === 'string') return value.trim().toLowerCase() === 'true';
  return false;
}

function parseQuestions(input: unknown): QuestionItem[] {
  if (!input || typeof input !== 'object') return [];
  const obj = input as Record<string, unknown>;
  const rawList = Array.isArray(obj.questions)
    ? obj.questions
    : typeof obj.question === 'string'
      ? [obj]
      : [];

  return rawList
    .filter((item): item is Record<string, unknown> => Boolean(item && typeof item === 'object'))
    .map((item) => {
      const multiRaw =
        item.is_multi_select ??
        item.isMultiSelect ??
        item.multi_select ??
        item.multiSelect ??
        item.allow_multiple ??
        item.allowMultiple ??
        item.multiple;
      const itemType = typeof item.type === 'string' ? item.type.trim().toLowerCase() : '';
      return {
        question: typeof item.question === 'string' ? item.question.trim() : '',
        options: Array.isArray(item.options)
          ? item.options.map((o) => String(o).trim()).filter(Boolean)
          : [],
        is_multi_select: toBoolean(multiRaw) || itemType === 'multi' || itemType === 'checkbox',
      };
    })
    .filter((q) => q.question.length > 0);
}

function parseOutputAnswers(output: unknown): { skipped: boolean; answers: QuestionAnswer[] } | null {
  if (!output || typeof output !== 'object') return null;
  const obj = output as Record<string, unknown>;
  const skipped = Boolean(obj.skipped);
  const answers = Array.isArray(obj.answers)
    ? (obj.answers as QuestionAnswer[])
    : [];
  return { skipped, answers };
}

/**
 * Interactive multiple-choice Question Box rendered when the assistant calls `ask_question`.
 */
export const QuestionBox = memo(function QuestionBox({
  part,
  onSubmitAnswer,
}: QuestionBoxProps) {
  const questions = useMemo(() => parseQuestions(part.input), [part.input]);
  const [selectedMap, setSelectedMap] = useState<Record<number, string[]>>({});
  const [otherSelectedMap, setOtherSelectedMap] = useState<Record<number, boolean>>({});
  const [otherTextMap, setOtherTextMap] = useState<Record<number, string>>({});
  const [multiOverrideMap, setMultiOverrideMap] = useState<Record<number, boolean>>({});

  const answered = parseOutputAnswers(part.output);
  const isWaiting = part.state === 'input-available';
  const isStreaming = part.state === 'input-streaming';
  const isMultiQuestion = (qIdx: number): boolean =>
    multiOverrideMap[qIdx] ?? Boolean(questions[qIdx]?.is_multi_select);

  if (part.state === 'output-available' && answered) {
    return (
      <div
        className="mb-3 rounded-xl border px-3.5 py-2.5 text-xs space-y-1.5"
        style={{
          backgroundColor: 'var(--bg-surface)',
          borderColor: 'var(--border-subtle)',
        }}
      >
        <div className="flex items-center gap-1.5 font-medium" style={{ color: 'var(--text-primary)' }}>
          {answered.skipped ? (
            <SkipForward className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--text-muted)' }} aria-hidden="true" />
          ) : (
            <Check className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--status-success)' }} aria-hidden="true" />
          )}
          <span>{answered.skipped ? 'Skipped question' : 'Answered'}</span>
        </div>
        {answered.answers.map((ans, idx) => {
          const otherTrimmed = ans.other?.trim();
          const selectedList = ans.selected || [];
          const choices = [
            ...selectedList,
            ...(otherTrimmed && !selectedList.includes(otherTrimmed) ? [otherTrimmed] : []),
          ];
          return (
            <div key={idx} className="pl-5 flex flex-wrap items-center gap-1.5" style={{ color: 'var(--text-muted)' }}>
              <span>{ans.question}</span>
              {choices.map((c, cIdx) => (
                <span
                  key={cIdx}
                  className="px-2 py-0.5 rounded-md border text-[11px] font-medium"
                  style={{
                    backgroundColor: 'var(--bg-elevated)',
                    borderColor: 'var(--border-strong)',
                    color: 'var(--text-primary)',
                  }}
                >
                  {c}
                </span>
              ))}
            </div>
          );
        })}
      </div>
    );
  }

  if (isStreaming || questions.length === 0) {
    return (
      <div
        className="mb-3 rounded-xl border px-3.5 py-2.5 text-xs flex items-center gap-2"
        style={{
          backgroundColor: 'var(--bg-surface)',
          borderColor: 'var(--border-subtle)',
          color: 'var(--text-muted)',
        }}
      >
        <HelpCircle className="w-3.5 h-3.5 shrink-0 animate-pulse" aria-hidden="true" />
        <span>Preparing question…</span>
      </div>
    );
  }

  const toggleOption = (qIdx: number, opt: string, multi: boolean) => {
    setSelectedMap((prev) => {
      const cur = prev[qIdx] ?? [];
      if (!multi) {
        return { ...prev, [qIdx]: [opt] };
      }
      const exists = cur.includes(opt);
      return {
        ...prev,
        [qIdx]: exists ? cur.filter((x) => x !== opt) : [...cur, opt],
      };
    });
    if (!multi) {
      setOtherSelectedMap((prev) => ({ ...prev, [qIdx]: false }));
    }
  };

  const toggleOther = (qIdx: number, multi: boolean) => {
    const next = !otherSelectedMap[qIdx];
    setOtherSelectedMap((prev) => ({ ...prev, [qIdx]: next }));
    if (!multi && next) {
      setSelectedMap((prev) => ({ ...prev, [qIdx]: [] }));
    }
  };

  const toggleMultiMode = (qIdx: number) => {
    const nextMulti = !isMultiQuestion(qIdx);
    setMultiOverrideMap((prev) => ({ ...prev, [qIdx]: nextMulti }));
    if (!nextMulti) {
      const cur = selectedMap[qIdx] ?? [];
      if (cur.length > 0) {
        setSelectedMap((prev) => ({ ...prev, [qIdx]: [cur[0]] }));
        setOtherSelectedMap((prev) => ({ ...prev, [qIdx]: false }));
      }
    }
  };

  const allReady = questions.every((_, qIdx) => {
    const picked = selectedMap[qIdx] ?? [];
    const hasOther = Boolean(otherSelectedMap[qIdx] && otherTextMap[qIdx]?.trim());
    return picked.length > 0 || hasOther;
  });

  const totalSelectedCount = questions.reduce((sum, _, qIdx) => {
    const pickedCount = (selectedMap[qIdx] ?? []).length;
    const otherCount = otherSelectedMap[qIdx] && otherTextMap[qIdx]?.trim() ? 1 : 0;
    return sum + pickedCount + otherCount;
  }, 0);
  const anyMulti = questions.some((_, qIdx) => isMultiQuestion(qIdx));

  const handleSubmit = () => {
    if (!onSubmitAnswer || !allReady) return;
    const answers: QuestionAnswer[] = questions.map((q, qIdx) => {
      const selected = selectedMap[qIdx] ?? [];
      const otherText = otherSelectedMap[qIdx] ? (otherTextMap[qIdx] ?? '').trim() : '';
      return {
        question: q.question,
        selected: otherText ? [...selected, otherText] : selected,
        ...(otherText ? { other: otherText } : {}),
      };
    });
    onSubmitAnswer(part.toolCallId, { answers });
  };

  const handleSkip = () => {
    if (!onSubmitAnswer) return;
    onSubmitAnswer(part.toolCallId, {
      skipped: true,
      note: 'User skipped the question; proceed using reasonable defaults.',
      answers: [],
    });
  };

  return (
    <section
      aria-label="Question from assistant"
      className="mb-3 rounded-xl border overflow-hidden"
      style={{
        backgroundColor: 'var(--bg-surface)',
        borderColor: 'var(--border-strong)',
      }}
    >
      <div
        className="flex items-center gap-2 px-3.5 py-2 border-b text-xs font-medium"
        style={{
          backgroundColor: 'var(--bg-elevated)',
          borderColor: 'var(--border-subtle)',
          color: 'var(--text-primary)',
        }}
      >
        <HelpCircle className="w-3.5 h-3.5 shrink-0" style={{ color: 'var(--status-calling)' }} aria-hidden="true" />
        <span>Clarification needed</span>
      </div>

      <div className="p-3.5 space-y-4">
        {questions.map((q, qIdx) => {
          const multi = isMultiQuestion(qIdx);
          const picked = selectedMap[qIdx] ?? [];
          const otherActive = Boolean(otherSelectedMap[qIdx]);
          const role = multi ? 'checkbox' : 'radio';

          return (
            <fieldset key={qIdx} className="m-0 p-0 border-0 space-y-2">
              <legend className="sr-only">{q.question}</legend>
              <div className="flex items-start justify-between gap-2 mb-1">
                <div className="text-xs sm:text-sm font-medium min-w-0" style={{ color: 'var(--text-primary)' }}>
                  {questions.length > 1 ? `${qIdx + 1}. ${q.question}` : q.question}
                  {multi && (
                    <span className="ml-2 text-[11px] font-normal" style={{ color: 'var(--text-muted)' }}>
                      (select all that apply)
                    </span>
                  )}
                </div>

                {isWaiting && (
                  <button
                    type="button"
                    aria-pressed={multi}
                    onClick={() => toggleMultiMode(qIdx)}
                    title={multi ? 'Switch to single choice' : 'Allow selecting multiple choices'}
                    className="inline-flex items-center gap-1.5 px-2 py-0.5 rounded-md border text-[11px] font-medium shrink-0 cursor-pointer transition-colors"
                    style={{
                      backgroundColor: multi ? 'var(--bg-hover)' : 'var(--bg-elevated)',
                      borderColor: multi ? 'var(--accent)' : 'var(--border-subtle)',
                      color: multi ? 'var(--text-primary)' : 'var(--text-muted)',
                    }}
                  >
                    <span
                      aria-hidden="true"
                      className="w-3 h-3 rounded-[3px] border flex items-center justify-center"
                      style={{
                        borderColor: multi ? 'var(--accent)' : 'var(--border-strong)',
                        backgroundColor: multi ? 'var(--accent)' : 'transparent',
                        color: 'var(--accent-contrast)',
                      }}
                    >
                      {multi && <Check className="w-2 h-2" />}
                    </span>
                    <span>Multi-select</span>
                  </button>
                )}
              </div>

              <div role={multi ? 'group' : 'radiogroup'} aria-label={q.question} className="space-y-1.5">
                {q.options.map((opt, optIdx) => {
                  const isChecked = picked.includes(opt);
                  return (
                    <button
                      key={`${qIdx}-${optIdx}`}
                      type="button"
                      role={role}
                      disabled={!isWaiting}
                      aria-checked={isChecked}
                      onClick={() => toggleOption(qIdx, opt, multi)}
                      className="w-full flex items-center gap-2.5 px-3 py-2 rounded-lg border text-left text-xs transition-colors cursor-pointer disabled:opacity-60"
                      style={{
                        backgroundColor: isChecked ? 'var(--bg-hover)' : 'var(--bg-elevated)',
                        borderColor: isChecked ? 'var(--accent)' : 'var(--border-subtle)',
                        color: 'var(--text-primary)',
                      }}
                    >
                      <span
                        aria-hidden="true"
                        className={`w-4 h-4 shrink-0 border flex items-center justify-center ${multi ? 'rounded' : 'rounded-full'}`}
                        style={{
                          borderColor: isChecked ? 'var(--accent)' : 'var(--border-strong)',
                          backgroundColor: isChecked ? 'var(--accent)' : 'transparent',
                          color: 'var(--accent-contrast)',
                        }}
                      >
                        {isChecked && <Check className="w-2.5 h-2.5" />}
                      </span>
                      <span className="font-mono text-[11px] opacity-60 shrink-0">
                        {optIdx + 1}.
                      </span>
                      <span className="min-w-0">{opt}</span>
                    </button>
                  );
                })}

                <div
                  className="rounded-lg border transition-colors"
                  style={{
                    backgroundColor: otherActive ? 'var(--bg-hover)' : 'var(--bg-elevated)',
                    borderColor: otherActive ? 'var(--accent)' : 'var(--border-subtle)',
                  }}
                >
                  <button
                    type="button"
                    role={role}
                    disabled={!isWaiting}
                    aria-checked={otherActive}
                    onClick={() => toggleOther(qIdx, multi)}
                    className="w-full flex items-center gap-2.5 px-3 py-2 text-left text-xs cursor-pointer disabled:opacity-60"
                    style={{ color: 'var(--text-primary)' }}
                  >
                    <span
                      aria-hidden="true"
                      className={`w-4 h-4 shrink-0 border flex items-center justify-center ${multi ? 'rounded' : 'rounded-full'}`}
                      style={{
                        borderColor: otherActive ? 'var(--accent)' : 'var(--border-strong)',
                        backgroundColor: otherActive ? 'var(--accent)' : 'transparent',
                        color: 'var(--accent-contrast)',
                      }}
                    >
                      {otherActive && <Check className="w-2.5 h-2.5" />}
                    </span>
                    <span className="font-mono text-[11px] opacity-60 shrink-0">
                      {q.options.length + 1}.
                    </span>
                    <span>Other</span>
                  </button>

                  {otherActive && (
                    <div className="px-3 pb-2.5 pt-0.5">
                      <input
                        type="text"
                        autoFocus
                        disabled={!isWaiting}
                        value={otherTextMap[qIdx] ?? ''}
                        onChange={(e) =>
                          setOtherTextMap((prev) => ({ ...prev, [qIdx]: e.target.value }))
                        }
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' && allReady) {
                            e.preventDefault();
                            handleSubmit();
                          }
                        }}
                        placeholder="Type your answer…"
                        className="w-full px-2.5 py-1.5 rounded-md border text-xs"
                        style={{
                          backgroundColor: 'var(--bg-surface)',
                          borderColor: 'var(--border-strong)',
                          color: 'var(--text-primary)',
                        }}
                      />
                    </div>
                  )}
                </div>
              </div>
            </fieldset>
          );
        })}

        {part.errorText && (
          <div role="alert" className="text-xs" style={{ color: 'var(--status-error)' }}>
            {part.errorText}
          </div>
        )}

        {isWaiting && onSubmitAnswer && (
          <div className="flex items-center justify-end gap-2 pt-1">
            <button
              type="button"
              onClick={handleSkip}
              className="px-2.5 py-1 rounded-lg border text-xs font-medium cursor-pointer min-h-[30px]"
              style={{
                backgroundColor: 'var(--bg-elevated)',
                borderColor: 'var(--border-subtle)',
                color: 'var(--text-muted)',
              }}
            >
              Skip
            </button>
            <button
              type="button"
              disabled={!allReady}
              onClick={handleSubmit}
              className="px-3.5 py-1 rounded-lg text-xs font-semibold cursor-pointer min-h-[30px] disabled:opacity-40 disabled:cursor-not-allowed"
              style={{
                backgroundColor: 'var(--accent)',
                color: 'var(--accent-contrast)',
              }}
            >
              {anyMulti && totalSelectedCount > 0 ? `Submit (${totalSelectedCount})` : 'Submit'}
            </button>
          </div>
        )}
      </div>
    </section>
  );
});
