interface SwitchControlProps {
  id: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  ariaLabel?: string;
}

export function SwitchControl({
  id,
  checked,
  onChange,
  disabled = false,
  ariaLabel,
}: SwitchControlProps) {
  return (
    <span className="inline-flex items-center justify-center min-w-[40px] min-h-[28px] shrink-0">
      <input
        id={id}
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-label={ariaLabel}
        onChange={(e) => onChange(e.target.checked)}
        {...({ switch: '', role: 'switch' } as Record<string, string>)}
        className="ui-switch"
      />
    </span>
  );
}
