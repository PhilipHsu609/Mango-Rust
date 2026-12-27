/**
 * Bottom sheets: a `<dialog data-sheet>` holding a `.sheet` with a `.sheet-body`.
 * Close by dragging down while the body is scrolled to its top, with the button
 * in the corner, by tapping outside, or with Escape.
 *
 * With `data-expandable`, dragging up on a phone stretches the sheet to the full
 * screen and then fires `sheet-expand`; the body does not scroll there.
 */
const openSheet = dialog => {
	if (!dialog.open) dialog.showModal();
	dialog.querySelector('.sheet-body').scrollTop = 0;
};

/**
 * Whether Back leads to an earlier page of the app. A page opened in a new tab
 * has a referrer but nothing before it, even after returning to it.
 */
const canGoBack = () => window.navigation ? navigation.canGoBack : history.length > 1;

document.querySelectorAll('dialog[data-sheet]').forEach(dialog => {
	const box = dialog.querySelector('.sheet');
	const body = dialog.querySelector('.sheet-body');
	const expandable = () => 'expandable' in dialog.dataset && matchMedia('(width < 48rem)').matches;
	let start = null; // where the finger went down, or null when this touch is not ours
	let direction = 0; // 0 undecided, 1 down to close, -1 up to expand
	let distance = 0;

	dialog.querySelectorAll('[data-sheet-close]').forEach(button => {
		button.addEventListener('click', () => dialog.close());
	});

	const setHeight = height => {
		box.style.height = box.style.maxHeight = `${height}px`;
	};
	const reset = () => {
		box.style.cssText = '';
	};

	box.addEventListener('touchstart', event => {
		const touch = event.touches[0];
		start = event.touches.length === 1 ?
			{ x: touch.clientX, y: touch.clientY, time: Date.now(), height: box.offsetHeight } : null;
		direction = 0;
		distance = 0;
	}, { passive: true });

	dialog.addEventListener('touchmove', event => {
		const inBody = body.contains(event.target);
		const input = event.target.matches('input, select, textarea');
		// Safari scrolls the page behind when nothing under the finger can scroll.
		if (event.cancelable && !input && (!inBody || expandable() || body.scrollHeight <= body.clientHeight)) event.preventDefault();
		if (!start || input) return;
		const touch = event.touches[0];
		const dy = touch.clientY - start.y;
		if (!direction) {
			const dx = Math.abs(touch.clientX - start.x);
			if (Math.abs(dy) < 6 && dx < 6) return;
			if (Math.abs(dy) > dx && dy > 0 && !(inBody && body.scrollTop > 0)) {
				direction = 1;
			} else if (Math.abs(dy) > dx && dy < 0 && expandable()) {
				direction = -1;
			} else {
				start = null;
				return;
			}
			start.y = touch.clientY;
			box.style.transition = 'none';
		}
		if (event.cancelable) event.preventDefault();
		distance = Math.max(0, (touch.clientY - start.y) * direction);
		if (direction > 0) box.style.transform = `translateY(${distance}px)`;
		else setHeight(Math.min(innerHeight, start.height + distance));
	}, { passive: false });

	const release = cancelled => {
		if (!direction) return;
		const speed = distance / (Date.now() - start.time);
		const far = !cancelled && (distance > 80 || (distance > 30 && speed > 0.5));
		const up = direction < 0;
		const { height } = start;
		direction = 0;
		start = null;
		if (!up) {
			reset();
			if (far) dialog.close();
			return;
		}
		box.style.transition = 'height 0.16s ease-out, max-height 0.16s ease-out';
		setHeight(far ? innerHeight : height);
		setTimeout(() => {
			if (far && dialog.open) dialog.dispatchEvent(new Event('sheet-expand'));
			else reset();
		}, 170);
	};
	box.addEventListener('touchend', () => release(false));
	box.addEventListener('touchcancel', () => release(true));
	dialog.addEventListener('close', reset);
});
