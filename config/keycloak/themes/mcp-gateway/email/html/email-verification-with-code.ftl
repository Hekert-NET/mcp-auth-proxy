<#import "template.ftl" as layout>
<@layout.emailLayout title="Confirm your email address" preview="Your confirmation code.">
<@layout.hello/>
<@layout.p>Enter this code to confirm your email address:</@layout.p>
<p style="margin:0 0 16px;font-size:28px;font-weight:700;letter-spacing:0.15em;">${code}</p>
</@layout.emailLayout>
