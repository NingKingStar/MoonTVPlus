declare module 'sharp' {
  interface ResizeOptions {
    fit?: 'inside' | 'cover' | 'contain' | 'fill' | 'outside';
    width?: number;
    height?: number;
    withoutEnlargement?: boolean;
  }

  interface PngOptions {
    compressionLevel?: number;
    palette?: boolean;
    quality?: number;
    effort?: number;
  }

  interface JpegOptions {
    quality?: number;
    mozjpeg?: boolean;
  }

  interface Metadata {
    format?: string;
    hasAlpha?: boolean;
  }

  interface Sharp {
    webp(): Sharp;
    rotate(): Sharp;
    resize(options?: ResizeOptions): Sharp;
    png(options?: PngOptions): Sharp;
    jpeg(options?: JpegOptions): Sharp;
    metadata(): Promise<Metadata>;
    toBuffer(): Promise<Buffer>;
  }

  interface SharpOptions {
    limitInputPixels?: number;
    failOn?: string;
  }

  interface SharpConstructor {
    (input?: Buffer, options?: SharpOptions): Sharp;
  }

  const sharp: SharpConstructor;
  export default sharp;
}
