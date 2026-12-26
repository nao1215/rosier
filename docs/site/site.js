// The recordings play only while they are on screen, and one button stops them all.
const videos = [...document.querySelectorAll('.window video')];
const button = document.querySelector('.pause');
const still = matchMedia('(prefers-reduced-motion: reduce)');
let stopped = false;
const seen = new Set();

function update() {
  for (const v of videos) {
    if (seen.has(v) && !stopped && !still.matches) v.play().catch(() => {});
    else v.pause();
  }
  button.textContent = stopped ? button.dataset.play : button.dataset.pause;
  button.hidden = still.matches;
}

const watch = new IntersectionObserver((entries) => {
  for (const e of entries) e.isIntersecting ? seen.add(e.target) : seen.delete(e.target);
  update();
}, { threshold: 0.25 });

videos.forEach((v) => watch.observe(v));
button.addEventListener('click', () => { stopped = !stopped; update(); });
still.addEventListener('change', update);

for (const b of document.querySelectorAll('.cmd button')) {
  if (!navigator.clipboard) break;
  b.hidden = false;
  const label = b.textContent;
  b.addEventListener('click', async () => {
    await navigator.clipboard.writeText(b.previousElementSibling.textContent);
    b.textContent = b.dataset.copied;
    setTimeout(() => { b.textContent = label; }, 1600);
  });
}
