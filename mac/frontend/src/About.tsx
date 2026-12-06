import banner from "./assets/banner.jpg";
import foto from "./assets/creador.jpg";
import { STR, type Lang } from "./i18n";

const WHATSAPP_URL = "https://wa.me/573246679945";
const PHONE_LABEL = "+57 324 667 9945";
const TIKTOK_URL = "https://www.tiktok.com/@omaryesidblanco?_r=1&_t=ZS-9BKX16nIUHU";
const INSTAGRAM_URL = "https://www.instagram.com/omar.y.blanco/";
const SITE_URL = "https://softwcloud.com/";

export function About({ lang }: { lang: Lang }) {
  const t = STR[lang];
  const skills = t.aboutSkills.split("|");

  return (
    <div className="about">
      <article className="about-card">
        <div className="about-cover">
          <div className="about-banner-clip">
            <img className="about-banner" src={banner} alt="" />
            <span className="about-banner-tint" aria-hidden="true" />
            <span className="about-cover-sweep" aria-hidden="true" />
          </div>
          <div className="about-photo">
            <span className="about-photo-ring" aria-hidden="true" />
            <span className="about-photo-frame">
              <img src={foto} alt="Omar Yesid Blanco" />
            </span>
            <span className="about-photo-status" aria-hidden="true" />
          </div>
        </div>

        <div className="about-body">
        <header className="about-head">
          <p className="about-kicker">{t.aboutKicker}</p>
          <h3>Omar Yesid Blanco</h3>
          <p className="about-role">{t.aboutRole}</p>
          <p className="about-location">
            <PinIcon />
            {t.aboutLocation}
          </p>
        </header>

        <p className="about-bio">{t.aboutBio}</p>

        <ul className="about-skills">
          {skills.map((skill) => (
            <li key={skill}>{skill}</li>
          ))}
        </ul>

        <a className="about-whatsapp" href={WHATSAPP_URL} target="_blank" rel="noopener noreferrer">
          <WhatsappIcon />
          <span>
            <strong>{t.aboutWhatsapp}</strong>
            <em>{PHONE_LABEL}</em>
          </span>
          <span className="about-whatsapp-go" aria-hidden="true">→</span>
        </a>

        <div className="about-divider">
          <span>{t.aboutSocial}</span>
        </div>

        <div className="about-social">
          <a className="about-social-btn tiktok" href={TIKTOK_URL} target="_blank" rel="noopener noreferrer">
            <TiktokIcon />
            <span>
              <strong>TikTok</strong>
              <em>@omaryesidblanco</em>
            </span>
          </a>
          <a className="about-social-btn instagram" href={INSTAGRAM_URL} target="_blank" rel="noopener noreferrer">
            <InstagramIcon />
            <span>
              <strong>Instagram</strong>
              <em>@omar.y.blanco</em>
            </span>
          </a>
        </div>

        <a className="about-site" href={SITE_URL} target="_blank" rel="noopener noreferrer">
          softwcloud.com
        </a>
        </div>
      </article>
    </div>
  );
}

function PinIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        d="M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11Z"
        fill="none"
        stroke="currentColor"
        strokeWidth="1.7"
        strokeLinejoin="round"
      />
      <circle cx="12" cy="10" r="2.3" fill="none" stroke="currentColor" strokeWidth="1.7" />
    </svg>
  );
}

function WhatsappIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="currentColor"
        d="M12.04 2C6.58 2 2.13 6.45 2.13 11.91c0 1.75.46 3.45 1.32 4.95L2.05 22l5.25-1.38c1.45.79 3.08 1.21 4.74 1.21 5.46 0 9.91-4.45 9.91-9.91C21.95 6.45 17.5 2 12.04 2Zm0 18.15c-1.48 0-2.93-.4-4.2-1.15l-.3-.18-3.12.82.83-3.04-.2-.31a8.2 8.2 0 0 1-1.26-4.38c0-4.54 3.7-8.24 8.25-8.24 4.54 0 8.24 3.7 8.24 8.24 0 4.55-3.7 8.24-8.24 8.24Zm4.52-6.16c-.25-.12-1.47-.72-1.69-.81-.23-.08-.39-.12-.56.13-.17.25-.64.81-.78.97-.14.17-.29.19-.54.06-.25-.12-1.05-.39-1.99-1.23-.74-.66-1.23-1.47-1.38-1.72-.14-.25-.02-.38.11-.51.11-.11.25-.29.37-.43.13-.15.17-.25.25-.42.08-.17.04-.31-.02-.43-.06-.12-.56-1.34-.76-1.84-.2-.48-.41-.42-.56-.43h-.48c-.17 0-.43.06-.66.31-.23.25-.86.85-.86 2.07 0 1.22.89 2.4 1.01 2.56.12.17 1.75 2.67 4.23 3.74.59.26 1.05.41 1.41.52.59.19 1.13.16 1.56.1.48-.07 1.47-.6 1.67-1.18.21-.58.21-1.07.14-1.18-.06-.1-.22-.16-.47-.28Z"
      />
    </svg>
  );
}

function TiktokIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <path
        fill="currentColor"
        d="M16.6 3c.3 2.2 1.7 3.8 3.9 4v3.1c-1.4.1-2.7-.3-3.9-1v6.2c0 3.6-2.6 6.2-6.1 6.2a6 6 0 0 1-6-6c0-3.6 3-6.4 6.8-6v3.2c-.3-.1-.6-.1-.9-.1-1.6 0-2.9 1.3-2.9 2.9 0 1.7 1.3 3 2.9 3 1.7 0 3-1.2 3-3.3V3h3.2Z"
      />
    </svg>
  );
}

function InstagramIcon() {
  return (
    <svg viewBox="0 0 24 24" aria-hidden="true">
      <rect x="3.2" y="3.2" width="17.6" height="17.6" rx="5" fill="none" stroke="currentColor" strokeWidth="1.8" />
      <circle cx="12" cy="12" r="4.1" fill="none" stroke="currentColor" strokeWidth="1.8" />
      <circle cx="17.3" cy="6.7" r="1.15" fill="currentColor" />
    </svg>
  );
}
