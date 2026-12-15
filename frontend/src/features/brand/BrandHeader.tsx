import nightjarMark from "./nightjar-mark.png";

export function BrandHeader() {
  return (
    <header className="site-header">
      <div className="wrap header-inner">
        <a className="brand" href="/">
          <img className="brand-mark" src={nightjarMark} width="42" height="24" alt="" />
          <span className="brand-copy">
            <span className="brand-name">Nightjar</span>
            <span className="brand-sub">dependency scanner</span>
          </span>
        </a>
      </div>
    </header>
  );
}
