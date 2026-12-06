/** Local equivalent of the missing `@gitvault-ui/screen-reader-heading` package. */
export function ScreenReaderHeading({ as: Tag = 'h2', text, id }: { as?: 'h1' | 'h2' | 'h3'; text: string; id?: string }) {
  return (
    <Tag id={id} className="sr-only">
      {text}
    </Tag>
  );
}
