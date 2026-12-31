const looks = {
  plain: "border border-edge bg-surface-2/40 hover:bg-surface-2",
  // The border shows in Windows contrast themes, which drop the background.
  primary: "border border-transparent bg-accent/12 font-medium text-accent hover:bg-accent/18",
  danger: "border border-edge text-bad hover:bg-bad/10",
} as const;

interface Props extends React.ComponentProps<"button"> {
  look?: keyof typeof looks;
}

export function Button({ look = "plain", className = "", ...rest }: Props) {
  return (
    <button
      type="button"
      className={`flex items-center gap-2 rounded-lg px-3 py-1.5 text-sm whitespace-nowrap disabled:opacity-60 ${looks[look]} ${className}`}
      {...rest}
    />
  );
}
