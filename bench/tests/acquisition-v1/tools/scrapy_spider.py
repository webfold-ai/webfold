"""Scrapy baselines for the crawl track. usage: scrapy_spider.py <mode: crawl|sitemap> <base-url>. Default settings except: robots obeyed,
8 concurrent requests, no delay, 1500-page cap (same cap every tool gets). LinkExtractor defaults (so .pdf links are skipped, as Scrapy's default does)."""
import sys
import scrapy
from scrapy.crawler import CrawlerProcess
from scrapy.linkextractors import LinkExtractor
from scrapy.spiders import SitemapSpider

mode, base = sys.argv[1], sys.argv[2]


class Crawl(scrapy.Spider):
    name = "crawl"
    start_urls = [base + "/"]
    le = LinkExtractor()

    def parse(self, response):
        if not hasattr(response, "text"):
            return
        for l in self.le.extract_links(response):
            yield response.follow(l.url, self.parse)


class SM(SitemapSpider):
    """sitemaps (from robots.txt) PLUS link following from the home page: the best a stock Scrapy spider does for discovery."""
    name = "sm"
    sitemap_urls = [base + "/robots.txt"]
    le = LinkExtractor()

    async def start(self):
        async for r in super().start():
            yield r
        yield scrapy.Request(base + "/", callback=self.parse)

    def parse(self, response):
        if not hasattr(response, "text"):
            return
        for l in self.le.extract_links(response):
            yield response.follow(l.url, self.parse)


p = CrawlerProcess(settings={"ROBOTSTXT_OBEY": True, "CONCURRENT_REQUESTS": 8, "DOWNLOAD_DELAY": 0, "LOG_LEVEL": "ERROR",
                             "CLOSESPIDER_PAGECOUNT": 1500, "USER_AGENT": "scrapy-baseline", "TELNETCONSOLE_ENABLED": False,
                             "HTTPCACHE_ENABLED": False, "REQUEST_FINGERPRINTER_IMPLEMENTATION": "2.7"})
p.crawl(Crawl if mode == "crawl" else SM)
p.start()
