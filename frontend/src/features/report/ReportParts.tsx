import {
	Fragment,
	type ReactNode,
	useId,
	useLayoutEffect,
	useRef,
	useState,
} from "react";

export function Panel({
	title,
	children,
	wide = false,
}: {
	title: string;
	children?: ReactNode;
	wide?: boolean;
}) {
	return (
		<section className={wide ? "panel panel-wide" : "panel"}>
			<h3>{title}</h3>
			{children}
		</section>
	);
}

export function Meta({
	rows,
}: {
	rows: [string, ReactNode, (string | undefined)?][];
}) {
	return (
		<dl className="meta">
			{rows.map(([label, value, tone]) => (
				<Fragment key={label}>
					<dt>{label}</dt>
					<dd className={tone}>{value}</dd>
				</Fragment>
			))}
		</dl>
	);
}

export function Disclosure({
	label,
	children,
	initiallyOpen = false,
}: {
	label: string;
	children: () => ReactNode;
	initiallyOpen?: boolean;
}) {
	const [open, setOpen] = useState(initiallyOpen);
	return (
		<details
			open={open}
			onToggle={(event) => setOpen(event.currentTarget.open)}
		>
			<summary>{label}</summary>
			{open && <div className="disclosure-body">{children()}</div>}
		</details>
	);
}

export const PAGE_SIZE = 20;

export function Paged<T>({
	label,
	items,
	render,
	list = false,
}: {
	label: string;
	items: readonly T[];
	render: (item: T) => ReactNode;
	list?: boolean;
}) {
	const [page, setPage] = useState(0);
	const focus = useRef<HTMLParagraphElement>(null);
	const focusPending = useRef(false);
	const id = useId();
	useLayoutEffect(() => {
		if (focusPending.current) {
			focusPending.current = false;
			focus.current?.focus();
		}
	});
	const from = page * PAGE_SIZE;
	const end = Math.min(from + PAGE_SIZE, items.length);
	const contents = items.slice(from, end).map((item, index) =>
		list ? (
			// biome-ignore lint/suspicious/noArrayIndexKey: Report rows are immutable; the global offset is stable.
			<li key={from + index}>{render(item)}</li>
		) : (
			// biome-ignore lint/suspicious/noArrayIndexKey: Report rows are immutable; the global offset is stable.
			<Fragment key={from + index}>{render(item)}</Fragment>
		),
	);
	function move(target: number) {
		focusPending.current = true;
		setPage(target);
	}

	return (
		<>
			{items.length > PAGE_SIZE && (
				<div className="report-pages">
					<p id={id} ref={focus} tabIndex={-1}>
						{label}: {from + 1}–{end} of {items.length}
					</p>
					<div className="report-page-buttons">
						<button
							type="button"
							aria-label={`Previous ${label.toLowerCase()} page`}
							aria-describedby={id}
							disabled={page === 0}
							onClick={() => move(page - 1)}
						>
							Previous
						</button>
						<button
							type="button"
							aria-label={`Next ${label.toLowerCase()} page`}
							aria-describedby={id}
							disabled={end === items.length}
							onClick={() => move(page + 1)}
						>
							Next
						</button>
					</div>
				</div>
			)}
			{list ? <ul>{contents}</ul> : contents}
		</>
	);
}
