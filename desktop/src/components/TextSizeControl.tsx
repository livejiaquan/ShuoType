import { textSizes } from "../textSize";

export default function TextSizeControl({ size, onChange }: { size: number; onChange: (size: number) => void }) {
  return <select className="select text-size-select" aria-label="介面文字大小" value={size} onChange={(event) => onChange(Number(event.target.value))}>{textSizes.map((value) => <option key={value} value={value}>{value === 100 ? "標準" : `${value}%`}</option>)}</select>;
}
