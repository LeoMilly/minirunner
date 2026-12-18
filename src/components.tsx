import type { ReactNode } from "react";

export function Card({
  title,
  action,
  children,
  testId,
}: {
  title: string;
  action?: ReactNode;
  children: ReactNode;
  testId?: string;
}) {
  return (
    <section
      data-testid={testId}
      className="rounded-2xl border border-black/5 bg-white p-4 shadow-card dark:border-white/10 dark:bg-zinc-900"
    >
      <div className="mb-3 flex items-center justify-between gap-3">
        <h2 className="text-sm font-semibold tracking-tight text-zinc-900 dark:text-zinc-100">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}

export function Gauge({
  label,
  value,
  display,
  tone,
}: {
  label: string;
  value: number;
  display: string;
  tone: "blue" | "green" | "orange" | "red";
}) {
  const pct = Math.max(0, Math.min(100, value));
  const radius = 42;
  const circumference = 2 * Math.PI * radius;
  const dash = (pct / 100) * circumference;
  const color = {
    blue: "#0A84FF",
    green: "#30D158",
    orange: "#FF9F0A",
    red: "#FF453A",
  }[tone];
  return (
    <div className="flex items-center gap-3">
      <svg viewBox="0 0 108 108" className="h-24 w-24 shrink-0">
        <circle cx="54" cy="54" r={radius} fill="none" stroke="currentColor" strokeWidth="8" className="text-zinc-200 dark:text-zinc-800" />
        <circle
          cx="54"
          cy="54"
          r={radius}
          fill="none"
          stroke={color}
          strokeWidth="8"
          strokeLinecap="round"
          strokeDasharray={`${dash} ${circumference - dash}`}
          transform="rotate(-90 54 54)"
        />
        <text x="54" y="58" textAnchor="middle" className="fill-zinc-900 text-[13px] font-semibold dark:fill-zinc-100">
          {Math.round(pct)}%
        </text>
      </svg>
      <div>
        <p className="text-xs font-medium uppercase tracking-wide text-zinc-500">{label}</p>
        <p className="mt-1 text-lg font-semibold tabular-nums">{display}</p>
      </div>
    </div>
  );
}

export function Sparkline({
  values,
  stroke,
  label,
}: {
  values: number[];
  stroke: string;
  label: string;
}) {
  const width = 320;
  const height = 56;
  const min = Math.min(...values, 0);
  const max = Math.max(...values, 1);
  const span = max - min || 1;
  const path = values
    .map((value, index) => {
      const x = values.length === 1 ? 0 : (index / (values.length - 1)) * width;
      const y = height - ((value - min) / span) * (height - 8) - 4;
      return `${index === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
  return (
    <div>
      <div className="mb-1 flex items-center justify-between text-xs text-zinc-500">
        <span>{label}</span>
        <span className="tabular-nums">{values.length ? values[values.length - 1].toFixed(0) : "—"}</span>
      </div>
      <svg viewBox={`0 0 ${width} ${height}`} className="h-14 w-full">
        <path d={path} fill="none" stroke={stroke} strokeWidth="2.5" strokeLinejoin="round" strokeLinecap="round" />
      </svg>
    </div>
  );
}

export function Button({
  children,
  onClick,
  tone = "secondary",
  testId,
  disabled,
  type = "button",
}: {
  children: ReactNode;
  onClick?: () => void;
  tone?: "primary" | "secondary" | "danger";
  testId?: string;
  disabled?: boolean;
  type?: "button" | "submit";
}) {
  const tones = {
    primary: "bg-[#0A84FF] text-white hover:bg-[#0070e0]",
    secondary:
      "bg-zinc-100 text-zinc-900 hover:bg-zinc-200 dark:bg-zinc-800 dark:text-zinc-100 dark:hover:bg-zinc-700",
    danger: "bg-[#FF453A] text-white hover:bg-[#e0362c]",
  };
  return (
    <button
      type={type}
      data-testid={testId}
      disabled={disabled}
      onClick={onClick}
      className={`rounded-xl px-3 py-2 text-sm font-medium transition disabled:cursor-not-allowed disabled:opacity-50 ${tones[tone]}`}
    >
      {children}
    </button>
  );
}

export function Field({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <label className="block text-sm">
      <span className="mb-1 block text-xs font-medium text-zinc-500">{label}</span>
      {children}
    </label>
  );
}

export const inputClass =
  "w-full rounded-xl border border-black/10 bg-white px-3 py-2 text-sm outline-none ring-[#0A84FF] focus:ring-2 dark:border-white/10 dark:bg-zinc-950";

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  testId,
}: {
  value: T;
  options: { id: T; label: string }[];
  onChange: (value: T) => void;
  testId?: string;
}) {
  return (
    <div data-testid={testId} className="flex rounded-xl bg-zinc-100 p-1 dark:bg-zinc-800">
      {options.map((option) => (
        <button
          key={option.id}
          type="button"
          onClick={() => onChange(option.id)}
          className={`flex-1 rounded-lg px-2 py-1.5 text-xs font-medium ${
            value === option.id
              ? "bg-white text-zinc-900 shadow-sm dark:bg-zinc-950 dark:text-zinc-100"
              : "text-zinc-500"
          }`}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
