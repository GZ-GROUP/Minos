import { useTranslation } from "react-i18next";

interface SparklineProps {
  values: number[];
  label: string;
}

export function Sparkline({ values, label }: SparklineProps) {
  const { t } = useTranslation("my-remote-servers");
  if (values.length < 2) {
    return (
      <div className="remote-empty" role="img" aria-label={label}>
        {t("notAvailable")}
      </div>
    );
  }
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || 1;
  const points = values.map((value, index) => {
    const x = (index / (values.length - 1)) * 100;
    const y = 28 - ((value - min) / span) * 24;
    return `${x.toFixed(2)},${y.toFixed(2)}`;
  });
  const area = `0,30 ${points.join(" ")} 100,30`;

  return (
    <svg className="remote-spark" viewBox="0 0 100 30" preserveAspectRatio="none" role="img" aria-label={label}>
      <polygon className="remote-spark__area" points={area} />
      <polyline className="remote-spark__line" points={points.join(" ")} vectorEffect="non-scaling-stroke" />
    </svg>
  );
}
