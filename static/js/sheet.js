/**
 * Bottom sheets: a `<dialog data-sheet>` holding a `.modal-box` with a `.sheet-body`.
 * Close by dragging down while the body is scrolled to its top, with the button
 * in the corner, by tapping outside, or with Escape.
 */
const openSheet = dialog => {
	if (!dialog.open) dialog.showModal();
	dialog.querySelector('.sheet-body').scrollTop = 0;
};

document.querySelectorAll('dialog[data-sheet]').forEach(dialog => {
	const box = dialog.querySelector('.modal-box');
	const body = dialog.querySelector('.sheet-body');
	let start = null; // where the finger went down, or null when this touch is not ours
	let dragging = false;
	let distance = 0;

	dialog.querySelectorAll('[data-sheet-close]').forEach(button => {
		button.addEventListener('click', () => dialog.close());
	});

	box.addEventListener('touchstart', event => {
		const touch = event.touches[0];
		start = event.touches.length === 1 ? { x: touch.clientX, y: touch.clientY, time: Date.now() } : null;
		dragging = false;
		distance = 0;
	}, { passive: true });

	box.addEventListener('touchmove', event => {
		if (!start) return;
		const touch = event.touches[0];
		const dy = touch.clientY - start.y;
		if (!dragging) {
			if (Math.abs(dy) < 6 && Math.abs(touch.clientX - start.x) < 6) return;
			const scrolled = body.contains(event.target) && body.scrollTop > 0;
			// Range inputs and sideways or upward swipes keep their normal behavior.
			if (dy <= Math.abs(touch.clientX - start.x) || scrolled || event.target.matches('input')) {
				start = null;
				return;
			}
			dragging = true;
			start.y = touch.clientY;
			box.style.transition = 'none';
		}
		distance = Math.max(0, touch.clientY - start.y);
		box.style.transform = `translateY(${distance}px)`;
		if (event.cancelable) event.preventDefault();
	}, { passive: false });

	const release = cancelled => {
		if (!dragging) return;
		const speed = distance / (Date.now() - start.time);
		dragging = false;
		start = null;
		box.style.transition = '';
		box.style.transform = '';
		if (!cancelled && (distance > 90 || (distance > 30 && speed > 0.5))) dialog.close();
	};
	box.addEventListener('touchend', () => release(false));
	box.addEventListener('touchcancel', () => release(true));
});
