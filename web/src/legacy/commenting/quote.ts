// Legacy source: packages/commenting/utils/quotes.ts (`getQuotedText`, unchanged).
export function getQuotedText(text: string): string {
  if (!text) return text

  const lines = text.split('\n')

  let quotes = ''
  for (const line of lines) {
    quotes = quotes.concat(`> ${line}\n`)
  }

  return quotes
}
