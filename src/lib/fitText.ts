// Encaixe do texto traduzido no balão: a maior fonte em que o texto quebrado cabe
// de verdade (altura e largura), medida no próprio DOM. O português costuma ser
// 20–30% mais longo que o inglês; com isso ele nunca vaza nem é cortado.

export const FIT_MIN_PX = 8;
export const FIT_MAX_PX = 26;

/**
 * Ajusta `text.style.fontSize` para o maior tamanho (entre `min` e `max`) em que o
 * conteúdo cabe dentro de `box`. Devolve o tamanho escolhido. Se nem o mínimo couber,
 * fica no mínimo (a quebra de palavras longas evita estouro na largura).
 */
export function fitFontSize(box: HTMLElement, text: HTMLElement, min = FIT_MIN_PX, max = FIT_MAX_PX): number {
  const fits = () => text.scrollHeight <= box.clientHeight + 0.5 && text.scrollWidth <= box.clientWidth + 1;
  let lo = min;
  let hi = max;
  let best = min;
  for (let i = 0; i < 10 && hi - lo > 0.25; i++) {
    const mid = (lo + hi) / 2;
    text.style.fontSize = `${mid}px`;
    if (fits()) {
      best = mid;
      lo = mid;
    } else {
      hi = mid;
    }
  }
  text.style.fontSize = `${best}px`;
  return best;
}
