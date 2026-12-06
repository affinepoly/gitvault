/**
 * Language colours for the language dot (legacy `primaryLanguage.color`, which
 * comes from Linguist). The REST repository body only has the language name,
 * so the common Linguist colours are kept here; unknown languages fall back to
 * the legacy default (`LanguageCircle` uses the attention colour when none).
 */
const COLORS: Record<string, string> = {
  C: '#555555',
  'C#': '#178600',
  'C++': '#f34b7d',
  CSS: '#663399',
  Clojure: '#db5855',
  CoffeeScript: '#244776',
  Dart: '#00B4AB',
  Dockerfile: '#384d54',
  Elixir: '#6e4a7e',
  Elm: '#60B5CC',
  Erlang: '#B83998',
  Go: '#00ADD8',
  Groovy: '#4298b8',
  HCL: '#844FBA',
  HTML: '#e34c26',
  Haskell: '#5e5086',
  Java: '#b07219',
  JavaScript: '#f1e05a',
  'Jupyter Notebook': '#DA5B0B',
  Kotlin: '#A97BFF',
  Lua: '#000080',
  Makefile: '#427819',
  Nix: '#7e7eff',
  OCaml: '#ef7a08',
  PHP: '#4F5D95',
  Perl: '#0298c3',
  PowerShell: '#012456',
  Python: '#3572A5',
  R: '#198CE7',
  Ruby: '#701516',
  Rust: '#dea584',
  SCSS: '#c6538c',
  Scala: '#c22d40',
  Shell: '#89e051',
  Swift: '#F05138',
  TeX: '#3D6117',
  TypeScript: '#3178c6',
  Vue: '#41b883',
  Zig: '#ec915c',
};

export const languageColor = (name: string | null | undefined): string | undefined => (name ? COLORS[name] : undefined);
