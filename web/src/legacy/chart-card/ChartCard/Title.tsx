/** Legacy source: packages/chart-card/ChartCard/Title.tsx (unchanged). */
import { clsx } from 'clsx';
import { use, useEffect } from 'react';
import { getNodeText } from '../shared';
import ChartCardContext from './context';

import styles from './Title.module.css';

export type TitleProps = {
  as?: 'h1' | 'h2' | 'h3' | 'h4' | 'h5' | 'h6';
  children: React.ReactNode;
  className?: string;
};

const Title = ({ as: Tag = 'h3', children, className }: TitleProps) => {
  const { setTitle, size } = use(ChartCardContext);
  useEffect(() => {
    setTitle(getNodeText(children));
  }, [setTitle, children]);
  return size !== 'sparkline' ? <Tag className={clsx(className, styles.ChartCardTitleHeading)}>{children}</Tag> : null;
};

export default Title;
